use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use tokio::sync::oneshot;

#[async_trait]
pub(crate) trait ApplyTarget: Eq + Send + Sync + 'static {
    const SKIP_SUPERSEDED: bool = false;
    type Value: Send + 'static;
    type Error: Send + 'static;

    async fn apply(
        &self,
        is_current: &(dyn Fn() -> bool + Sync),
    ) -> Result<Self::Value, Self::Error>;
}

type Outcome<T> = Result<<T as ApplyTarget>::Value, <T as ApplyTarget>::Error>;

struct Job<T: ApplyTarget> {
    target: T,
    reply: oneshot::Sender<Option<Outcome<T>>>,
}

struct Slot<T: ApplyTarget> {
    running: bool,
    max_seq: u64,
    running_cancelled: bool,
    pending: Option<Job<T>>,
    last_success: Option<T>,
}

impl<T: ApplyTarget> Slot<T> {
    fn submit(&mut self, seq: u64, job: Job<T>) -> Option<Job<T>> {
        if seq < self.max_seq {
            let _ = job.reply.send(None);
            return None;
        }
        self.max_seq = seq;
        if self.running {
            if let Some(old) = self.pending.replace(job) {
                let _ = old.reply.send(None);
            }
            return None;
        }
        self.start(job)
    }

    fn start(&mut self, job: Job<T>) -> Option<Job<T>> {
        if self.last_success.as_ref() == Some(&job.target) {
            let _ = job.reply.send(None);
            return None;
        }
        self.running = true;
        self.running_cancelled = false;
        Some(job)
    }

    fn cancel(&mut self) {
        if let Some(job) = self.pending.take() {
            let _ = job.reply.send(None);
        }
        self.last_success = None;
        self.running_cancelled = self.running;
    }

    fn finish(&mut self, job: Job<T>, outcome: Outcome<T>) -> Option<Job<T>> {
        let superseded = T::SKIP_SUPERSEDED && !self.is_current();
        // A failed replacement may have changed the previous loadout.
        self.last_success =
            (outcome.is_ok() && !self.running_cancelled && !superseded).then_some(job.target);
        let reply = if superseded && outcome.is_ok() {
            None
        } else {
            Some(outcome)
        };
        let _ = job.reply.send(reply);
        self.running = false;
        self.pending.take().and_then(|next| self.start(next))
    }

    fn is_current(&self) -> bool {
        !self.running_cancelled && self.pending.is_none()
    }
}

pub(crate) struct ApplyQueue<T: ApplyTarget>(Arc<Mutex<Slot<T>>>);

impl<T: ApplyTarget> Default for ApplyQueue<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Slot {
            running: false,
            max_seq: 0,
            running_cancelled: false,
            pending: None,
            last_success: None,
        })))
    }
}

impl<T: ApplyTarget> ApplyQueue<T> {
    pub(crate) fn cancel(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cancel();
    }

    pub(crate) fn cancel_through(&self, seq: u64) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seq > slot.max_seq {
            slot.max_seq = seq;
            slot.cancel();
        }
    }

    pub(crate) async fn submit(
        &self,
        seq: u64,
        target: T,
    ) -> Result<Option<Outcome<T>>, oneshot::error::RecvError> {
        let (reply, result) = oneshot::channel();
        let first = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .submit(seq, Job { target, reply });
        if let Some(mut job) = first {
            let slot = self.0.clone();
            tokio::spawn(async move {
                let is_current = || {
                    slot.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .is_current()
                };
                loop {
                    let outcome = job.target.apply(&is_current).await;
                    let Some(next) = slot
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .finish(job, outcome)
                    else {
                        break;
                    };
                    job = next;
                }
            });
        }
        result.await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(PartialEq, Eq)]
    struct Target<const SKIP: bool = false>(&'static str);

    #[async_trait]
    impl<const SKIP: bool> ApplyTarget for Target<SKIP> {
        const SKIP_SUPERSEDED: bool = SKIP;
        type Value = ();
        type Error = ();

        async fn apply(&self, _: &(dyn Fn() -> bool + Sync)) -> Outcome<Self> {
            unreachable!()
        }
    }

    fn slot<const SKIP: bool>() -> Slot<Target<SKIP>> {
        Arc::into_inner(ApplyQueue::default().0)
            .unwrap()
            .into_inner()
            .unwrap()
    }

    fn job<const SKIP: bool>(
        name: &'static str,
    ) -> (
        Job<Target<SKIP>>,
        oneshot::Receiver<Option<Outcome<Target<SKIP>>>>,
    ) {
        let (reply, rx) = oneshot::channel();
        (
            Job {
                target: Target(name),
                reply,
            },
            rx,
        )
    }

    #[test]
    fn older_requests_cannot_replace_pending_or_start_after_completion() {
        let mut slot = slot::<false>();
        let first = slot.submit(1, job("A").0).unwrap();
        assert!(slot.submit(4, job("D").0).is_none());
        let (late, mut skipped) = job("C");
        assert!(slot.submit(3, late).is_none());
        assert_eq!(skipped.try_recv(), Ok(None));
        let next = slot.finish(first, Ok(())).unwrap();
        assert_eq!(next.target.0, "D");
        assert!(slot.finish(next, Ok(())).is_none());
        let (late, mut skipped) = job("B");
        assert!(slot.submit(2, late).is_none());
        assert_eq!(skipped.try_recv(), Ok(None));
    }

    #[test]
    fn cancel_clears_pending_and_success_but_keeps_sequence() {
        let mut slot = slot::<false>();
        let initial = slot.submit(1, job("A").0).unwrap();
        assert!(slot.finish(initial, Ok(())).is_none());
        let running = slot.submit(2, job("B").0).unwrap();
        let (pending, mut cancelled) = job("C");
        assert!(slot.submit(4, pending).is_none());
        slot.cancel();
        assert!(slot.last_success.is_none());
        assert_eq!(cancelled.try_recv(), Ok(None));
        assert!(slot.finish(running, Ok(())).is_none());
        assert!(slot.last_success.is_none());
        let (late, mut skipped) = job("A");
        assert!(slot.submit(3, late).is_none());
        assert_eq!(skipped.try_recv(), Ok(None));
        assert!(slot.submit(5, job("B").0).is_some());
    }

    #[tokio::test]
    async fn sequenced_cancel_skips_late_requests_and_leaves_newer_requests_current() {
        let queue = ApplyQueue::<Target<true>>::default();
        queue.cancel_through(2);
        assert_eq!(queue.submit(1, Target("old")).await.unwrap(), None);

        let running = queue.0.lock().unwrap().submit(3, job("new").0);
        assert!(running.is_some());
        queue.cancel_through(2);
        assert!(queue.0.lock().unwrap().is_current());
        queue.cancel_through(4);
        assert!(!queue.0.lock().unwrap().is_current());
    }

    #[test]
    fn runs_latest_pending_then_skips_same_success() {
        let mut slot = slot::<false>();
        let first = slot.submit(1, job("A").0).unwrap();
        let (second, mut superseded) = job("B");
        assert!(slot.submit(2, second).is_none());
        assert!(slot.submit(3, job("C").0).is_none());
        assert_eq!(superseded.try_recv(), Ok(None));
        let next = slot.finish(first, Ok(())).unwrap();
        assert_eq!(next.target.0, "C");
        assert!(slot.submit(4, job("C").0).is_none());
        assert!(slot.finish(next, Ok(())).is_none());
        assert!(slot.submit(5, job("C").0).is_none());
        let other = slot.submit(6, job("B").0).unwrap();
        assert!(slot.submit(7, job("C").0).is_none());
        assert_eq!(slot.finish(other, Err(())).unwrap().target.0, "C");
    }

    #[test]
    fn superseded_rune_jobs_do_not_report_or_record_success() {
        let mut slot = slot::<true>();
        let (first, mut reply) = job("A");
        let first = slot.submit(1, first).unwrap();
        assert!(slot.is_current());
        let (second, mut next_reply) = job("B");
        assert!(slot.submit(2, second).is_none());
        assert!(!slot.is_current());
        let next = slot.finish(first, Ok(())).unwrap();
        assert_eq!(reply.try_recv(), Ok(None));
        assert!(slot.last_success.is_none());
        slot.cancel();
        assert!(!slot.is_current());
        assert!(slot.finish(next, Ok(())).is_none());
        assert_eq!(next_reply.try_recv(), Ok(None));
        assert!(slot.last_success.is_none());
    }
}
