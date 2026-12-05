//! The workers that seal and open bulk chunks, and whose job they run
//! next.
//!
//! A process has one set of worker threads (`crypto::pool`), shared by
//! every session in it. A job is submitted under the class of the session
//! it works for ([`Workers::spawn`]) and waits with the jobs of its class;
//! a worker that is free runs the job whose class's turn it is
//! ([`super::class`]): a chunk of live media does not wait behind the
//! chunks of an object transfer submitted before it.
//!
//! The units a [`Policy`] divides here are the worker threads: a thread
//! reserved to a class runs no other class's jobs, and a class's limit is
//! the most threads its jobs run on at once.

use std::collections::VecDeque;
use std::sync::Arc;

use super::class::{Class, Ledger, Policy, PolicyError};

type Job = Box<dyn FnOnce() + Send + 'static>;

/// How many jobs of one class a set of workers has room to queue before
/// the queue grows. Each session keeps a bounded number in flight
/// (`send::SEALING_PER_WORKER`, `recv::MAX_IN_FLIGHT`).
const QUEUED: usize = 1024;

/// A process's bulk workers.
#[derive(Clone)]
pub struct Workers(Arc<Inner>);

struct Inner {
    threads: Arc<rayon::ThreadPool>,
    jobs: parking_lot::Mutex<Jobs>,
}

/// The jobs not yet begun, and the threads running jobs by class.
///
/// Invariant: a job that may run (its class may hold one more thread) is
/// queued only while every thread that could run it is busy or has a
/// [`Workers::run`] pending: one is submitted with every job, and a
/// thread that ends a job takes the next before it returns.
struct Jobs {
    queued: [VecDeque<Job>; Class::ALL.len()],
    ledger: Ledger,
}

impl Jobs {
    /// The job whose turn it is, its class counted as running it.
    fn next(&mut self) -> Option<(Class, Job)> {
        let queued = &self.queued;
        let class = self.ledger.next(|class| !queued[class.index()].is_empty())?;
        let job = self.queued[class.index()].pop_front().expect("a class is served only while it has a job queued");
        Some((class, job))
    }
}

impl Workers {
    /// The workers `threads`, their jobs ordered as `policy` says.
    ///
    /// # Errors
    ///
    /// When `policy` cannot divide the threads ([`PolicyError`]).
    pub fn new(threads: Arc<rayon::ThreadPool>, policy: Policy) -> Result<Self, PolicyError> {
        let ledger = Ledger::new(threads.current_num_threads(), policy)?;
        let queued = std::array::from_fn(|_| VecDeque::with_capacity(QUEUED));
        Ok(Self(Arc::new(Inner { threads, jobs: parking_lot::Mutex::new(Jobs { queued, ledger }) })))
    }

    /// How many threads there are.
    #[must_use]
    pub fn threads(&self) -> usize {
        self.0.threads.current_num_threads()
    }

    /// Run `job` on a worker, in the turn of `class`. A job that panics
    /// is reported and ends; the workers go on.
    pub fn spawn(&self, class: Class, job: impl FnOnce() + Send + 'static) {
        {
            let mut jobs = self.0.jobs.lock();
            if jobs.queued[class.index()].is_empty() {
                jobs.ledger.rejoined(class);
            }
            jobs.queued[class.index()].push_back(Box::new(job));
        }
        let this = self.clone();
        self.0.threads.spawn(move || this.run());
    }

    /// Run queued jobs, each in its turn, until none may run.
    fn run(&self) {
        loop {
            let next = self.0.jobs.lock().next();
            let Some((class, job)) = next else { return };
            if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                tracing::error!(?class, panic = crate::v4::io::panic_message(&*panic), "bulk worker: job panicked");
            }
            self.0.jobs.lock().ledger.gave_back(class);
        }
    }
}

impl std::fmt::Debug for Workers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let jobs = self.0.jobs.lock();
        f.debug_struct("Workers")
            .field("threads", &self.threads())
            .field("running", &jobs.ledger.held())
            .field("queued", &jobs.queued.each_ref().map(VecDeque::len))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::v4::bulk::class::Bound;

    fn workers(threads: usize, policy: Policy) -> Workers {
        let threads = rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("worker threads");
        Workers::new(Arc::new(threads), policy).expect("the policy divides the threads")
    }

    /// One worker, kept busy until what this returns is dropped: jobs
    /// submitted meanwhile are all queued when it takes its next. The
    /// job keeping it busy is of the class that has no pass, so every
    /// weighted class starts level.
    fn one_busy_worker(policy: Policy) -> (Workers, mpsc::Sender<()>) {
        let workers = workers(1, policy);
        let (begun_tx, begun) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        workers.spawn(Class::Realtime, move || {
            begun_tx.send(()).expect("the test waits");
            let _ = held.recv();
        });
        begun.recv().expect("the worker began its job");
        (workers, release)
    }

    #[test]
    fn a_job_with_a_deadline_runs_before_jobs_submitted_before_it() {
        let (workers, release) = one_busy_worker(Policy::default());
        let (ran_tx, ran) = mpsc::channel();
        for class in [Class::Background, Class::Bulk, Class::Interactive, Class::Realtime] {
            let ran_tx = ran_tx.clone();
            workers.spawn(class, move || ran_tx.send(class).expect("the test waits"));
        }
        drop(release);
        let order: Vec<Class> = ran.iter().take(4).collect();
        assert_eq!(order, [Class::Realtime, Class::Interactive, Class::Bulk, Class::Background]);
    }

    #[test]
    fn jobs_of_one_class_run_in_the_order_submitted() {
        let (workers, release) = one_busy_worker(Policy::default());
        let (ran_tx, ran) = mpsc::channel();
        for job in 0..8 {
            let ran_tx = ran_tx.clone();
            workers.spawn(Class::Bulk, move || ran_tx.send(job).expect("the test waits"));
        }
        drop(release);
        assert_eq!(ran.iter().take(8).collect::<Vec<_>>(), (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn a_job_that_panics_does_not_stop_the_workers() {
        let workers = workers(1, Policy::default());
        let (ran_tx, ran) = mpsc::channel();
        workers.spawn(Class::Bulk, || panic!("a job's own failure"));
        workers.spawn(Class::Bulk, move || ran_tx.send(()).expect("the test waits"));
        ran.recv().expect("the next job ran");
    }

    #[test]
    fn a_thread_reserved_to_a_class_runs_no_other_classs_jobs() {
        let policy = Policy { realtime: Bound { reserved: 1, limit: None }, ..Policy::default() };
        let workers = workers(2, policy);
        let (begun_tx, begun) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let held = Arc::new(parking_lot::Mutex::new(held));
        for _ in 0..2 {
            let (begun_tx, held) = (begun_tx.clone(), Arc::clone(&held));
            workers.spawn(Class::Bulk, move || {
                begun_tx.send(Class::Bulk).expect("the test waits");
                let _ = held.lock().recv();
            });
        }
        assert_eq!(begun.recv(), Ok(Class::Bulk));
        // The second bulk job has no thread it may run on; a realtime job
        // submitted after it runs at once, on the reserved one.
        let realtime_begun = begun_tx.clone();
        workers.spawn(Class::Realtime, move || realtime_begun.send(Class::Realtime).expect("the test waits"));
        assert_eq!(begun.recv(), Ok(Class::Realtime));
        drop(release);
        assert_eq!(begun.recv(), Ok(Class::Bulk));
    }
}
