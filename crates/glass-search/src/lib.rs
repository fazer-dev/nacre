//! The engine behind desktop search.
//!
//! - [`score`]: how well a name matches what was typed.
//! - [`index`]: every file under a folder, kept in memory, searched on all cores, refreshed by looking only at folders
//!   that changed, and saved so it is ready at the next start.
//! - [`contents`]: words inside text files.
//! - [`convert`]: "10 km in miles".
//! - [`Engine`]: all of it on background threads, so typing never waits.
pub mod contents;
pub mod convert;
pub mod index;
pub mod score;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

/// What the file search found for one question.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    /// The question's number, as given to [`Engine::ask`].
    pub question: u64,
    pub files: Vec<index::Hit>,
    pub contents: Vec<contents::Found>,
    /// Files known so far, and whether the index is still being built.
    pub known: usize,
    pub building: bool,
    /// The names have been searched; the text inside files may follow.
    pub complete: bool,
}

enum Job {
    Ask(u64, String),
    Refresh,
}

pub struct Engine {
    jobs: Sender<Job>,
    answers: Receiver<Answer>,
}

impl Engine {
    /// Index `root` (remembering it in `cache`) and answer questions. `look_inside`: folders whose text files are also
    /// read for the words.
    pub fn start(root: PathBuf, cache: Option<PathBuf>, look_inside: Vec<PathBuf>) -> Engine {
        let (jobs, job_rx) = channel::<Job>();
        let (answer_tx, answers) = channel::<Answer>();
        let current = Arc::new(RwLock::new(Arc::new(cache.as_deref().and_then(|c| index::Index::load(c, &root)).unwrap_or_else(|| index::Index::empty(&root)))));
        let building = Arc::new(std::sync::atomic::AtomicBool::new(true));
        // the builder: first at once, then whenever asked (and the old index serves meanwhile)
        let (again, again_rx) = channel::<()>();
        {
            let (current, building) = (current.clone(), building.clone());
            std::thread::Builder::new().name("glass-indexer".into()).spawn(move || {
                let mut last = Instant::now() - Duration::from_secs(3600);
                loop {
                    if last.elapsed() > Duration::from_secs(20) {
                        building.store(true, std::sync::atomic::Ordering::Relaxed);
                        let old = current.read().map(|c| c.clone()).unwrap_or_else(|p| p.into_inner().clone());
                        let (new, changed) = old.refreshed(index::LIMIT);
                        if changed {
                            if let Some(c) = &cache {
                                let _ = new.save(c);
                            }
                            if let Ok(mut w) = current.write() {
                                *w = Arc::new(new);
                            }
                        }
                        building.store(false, std::sync::atomic::Ordering::Relaxed);
                        last = Instant::now();
                    }
                    match again_rx.recv_timeout(Duration::from_secs(600)) {
                        Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(_) => return,
                    }
                }
            }).ok();
        }
        std::thread::Builder::new().name("glass-search".into()).spawn(move || {
            while let Ok(mut job) = job_rx.recv() {
                // only the newest question matters
                while let Ok(newer) = job_rx.try_recv() {
                    if matches!(job, Job::Refresh) {
                        let _ = again.send(());
                    }
                    job = newer;
                }
                let (question, text) = match job {
                    Job::Refresh => {
                        let _ = again.send(());
                        continue;
                    }
                    Job::Ask(q, t) => (q, t),
                };
                let index = current.read().map(|c| c.clone()).unwrap_or_else(|p| p.into_inner().clone());
                let busy = building.load(std::sync::atomic::Ordering::Relaxed);
                let files = index.search(&text, 40);
                let mut answer = Answer { question, files, contents: vec![], known: index.len(), building: busy, complete: false };
                if answer_tx.send(answer.clone()).is_err() {
                    return;
                }
                if text.trim().chars().count() >= 3 {
                    answer.contents = contents::search(&look_inside, text.trim(), 6, Duration::from_millis(250));
                }
                answer.complete = true;
                if answer_tx.send(answer).is_err() {
                    return;
                }
            }
        }).ok();
        Engine { jobs, answers }
    }
    pub fn ask(&self, question: u64, text: &str) {
        let _ = self.jobs.send(Job::Ask(question, text.to_string()));
    }
    /// Look at the folders again soon.
    pub fn refresh(&self) {
        let _ = self.jobs.send(Job::Refresh);
    }
    /// The newest answer that has arrived.
    pub fn poll(&self) -> Option<Answer> {
        let mut last = None;
        while let Ok(a) = self.answers.try_recv() {
            last = Some(a);
        }
        last
    }
}
