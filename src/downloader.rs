//! Threaded download manager: progress, pause, resume and cancel.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use crate::lock::lock;
use crate::store::{self, DownloadRow};

const CHUNK: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JobStatus {
    Queued,
    Downloading,
    Paused,
    Done,
    Error,
    Cancelled,
}

impl JobStatus {
    pub fn label(&self) -> String {
        let lang = &crate::cur_lang();
        crate::tr(
            lang,
            match self {
                JobStatus::Queued => "queued",
                JobStatus::Downloading => "downloading",
                JobStatus::Paused => "paused",
                JobStatus::Done => "done",
                JobStatus::Error => "error",
                JobStatus::Cancelled => "cancelled",
            },
        )
    }

    fn as_db(self) -> &'static str {
        match self {
            JobStatus::Queued => "queued",
            JobStatus::Downloading => "downloading",
            JobStatus::Paused => "paused",
            JobStatus::Done => "done",
            JobStatus::Error => "error",
            JobStatus::Cancelled => "cancelled",
        }
    }

    fn from_db(text: &str) -> Option<Self> {
        match text {
            "queued" => Some(JobStatus::Queued),
            "downloading" => Some(JobStatus::Downloading),
            "paused" => Some(JobStatus::Paused),
            "done" => Some(JobStatus::Done),
            "error" => Some(JobStatus::Error),
            "cancelled" => Some(JobStatus::Cancelled),
            _ => None,
        }
    }
}

pub struct JobSnapshot {
    pub id: String,
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub status: JobStatus,
    pub error: String,
    /// False for restored jobs: their signed URL expired with the process.
    pub resumable: bool,
    pub dest: PathBuf,
}

struct JobInner {
    id: String,
    name: String,
    url: String,
    dest: PathBuf,
    total: Mutex<u64>,
    done: Mutex<u64>,
    status: Mutex<JobStatus>,
    error: Mutex<String>,
    paused: AtomicBool,
    cancelled: AtomicBool,
    created_at: i64,
    saved_at: Mutex<Instant>,
}

pub struct DownloadManager {
    jobs: Mutex<HashMap<String, Arc<JobInner>>>,
    order: Mutex<Vec<String>>,
    client: reqwest::blocking::Client,
    next: Mutex<u64>,
}

impl DownloadManager {
    pub fn new() -> Self {
        let mut next = 1u64;
        let mut jobs: HashMap<String, Arc<JobInner>> = HashMap::new();
        let mut order = Vec::new();
        let mut downgraded = Vec::new();
        store::downloads_prune(200);
        for row in store::downloads_all() {
            if let Some(n) = row.id.strip_prefix('j').and_then(|s| s.parse::<u64>().ok()) {
                next = next.max(n + 1);
            }
            let saved = JobStatus::from_db(&row.status).unwrap_or(JobStatus::Error);
            // Workers do not survive a restart: unfinished jobs become paused.
            // Their signed URL is gone, so resuming happens from the game card.
            let status = match saved {
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Paused => JobStatus::Paused,
                other => other,
            };
            let id = row.id.clone();
            let job = Arc::new(JobInner {
                id: id.clone(),
                name: row.name,
                url: String::new(),
                dest: PathBuf::from(row.dest),
                total: Mutex::new(row.total),
                done: Mutex::new(row.done),
                status: Mutex::new(status),
                error: Mutex::new(row.error),
                paused: AtomicBool::new(false),
                cancelled: AtomicBool::new(false),
                created_at: row.created_at,
                saved_at: Mutex::new(Instant::now()),
            });
            if status != saved {
                downgraded.push(job.clone());
            }
            jobs.insert(id.clone(), job);
            order.push(id);
        }
        for job in downgraded {
            Self::save(&job);
        }
        Self {
            jobs: Mutex::new(jobs),
            order: Mutex::new(order),
            client: reqwest::blocking::Client::builder()
                .timeout(None)
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
                .build()
                // Fatal TLS backend failure at startup; without a client there are no
                // possible downloads and the rest of the app wouldn't work either.
                .expect("downloads HTTP client"),
            next: Mutex::new(next),
        }
    }

    pub fn add(&self, this: &Arc<Self>, name: String, url: String, dest: PathBuf) -> String {
        let mut n = lock(&self.next);
        *n += 1;
        let id = format!("j{n}");
        let job = Arc::new(JobInner {
            id: id.clone(),
            name,
            url,
            dest,
            total: Mutex::new(0),
            done: Mutex::new(0),
            status: Mutex::new(JobStatus::Queued),
            error: Mutex::new(String::new()),
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            created_at: now_secs(),
            saved_at: Mutex::new(Instant::now()),
        });
        lock(&self.jobs).insert(id.clone(), job.clone());
        lock(&self.order).push(id.clone());
        Self::save(&job);
        store::downloads_prune(200);
        let mgr = Arc::clone(this);
        std::thread::spawn(move || Self::work(&mgr, job));
        id
    }

    pub fn pause(&self, id: &str) {
        let job = lock(&self.jobs).get(id).cloned();
        if let Some(j) = job {
            if *lock(&j.status) == JobStatus::Downloading {
                j.paused.store(true, Ordering::SeqCst);
                *lock(&j.status) = JobStatus::Paused;
                Self::save(&j);
            }
        }
    }

    /// Restarts the worker of a paused/failed job (resumes via Range).
    pub fn resume_with(this: &Arc<Self>, id: &str) {
        let job = lock(&this.jobs).get(id).cloned();
        if let Some(j) = job {
            let st = *lock(&j.status);
            if st == JobStatus::Paused || st == JobStatus::Error {
                if j.url.is_empty() {
                    // Restored from a previous run: the signed link is gone.
                    *lock(&j.error) = crate::tr(
                        &crate::cur_lang(),
                        "The download link expired. Start it again from the game card.",
                    );
                    *lock(&j.status) = JobStatus::Error;
                    Self::save(&j);
                    return;
                }
                j.paused.store(false, Ordering::SeqCst);
                j.cancelled.store(false, Ordering::SeqCst);
                *lock(&j.status) = JobStatus::Queued;
                Self::save(&j);
                let mgr = Arc::clone(this);
                std::thread::spawn(move || Self::work(&mgr, j));
            }
        }
    }

    pub fn cancel(&self, id: &str) {
        let job = lock(&self.jobs).get(id).cloned();
        if let Some(j) = job {
            j.cancelled.store(true, Ordering::SeqCst);
            j.paused.store(false, Ordering::SeqCst);
            let st = *lock(&j.status);
            if matches!(
                st,
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Paused | JobStatus::Error
            ) {
                *lock(&j.status) = JobStatus::Cancelled;
                Self::save(&j);
            }
        }
    }

    pub fn snapshot(&self) -> Vec<JobSnapshot> {
        let jobs = lock(&self.jobs);
        let order = lock(&self.order);
        order
            .iter()
            .filter_map(|id| jobs.get(id))
            .map(|j| {
                let status = *lock(&j.status);
                JobSnapshot {
                    id: j.id.clone(),
                    name: j.name.clone(),
                    done: *lock(&j.done),
                    total: *lock(&j.total),
                    status,
                    error: lock(&j.error).clone(),
                    resumable: !j.url.is_empty()
                        && matches!(status, JobStatus::Paused | JobStatus::Error),
                    dest: j.dest.clone(),
                }
            })
            .collect()
    }

    /// Persists the current state. The URL is intentionally not stored.
    fn save(job: &JobInner) {
        let done = *lock(&job.done);
        let total = *lock(&job.total);
        let status = lock(&job.status).as_db().to_string();
        let error = lock(&job.error).clone();
        store::download_save(&DownloadRow {
            id: job.id.clone(),
            name: job.name.clone(),
            dest: job.dest.display().to_string(),
            done,
            total,
            status,
            error,
            created_at: job.created_at,
        });
    }

    fn work(mgr: &Arc<Self>, job: Arc<JobInner>) {
        if job.cancelled.load(Ordering::SeqCst) {
            return;
        }
        *lock(&job.status) = JobStatus::Downloading;
        Self::save(&job);
        crate::meta_auth::note(
            "download",
            &format!("start {} → {}", job.name, job.dest.display()),
        );
        match Self::fetch(&mgr.client, &job) {
            Ok(()) => {
                *lock(&job.status) = JobStatus::Done;
                Self::save(&job);
                let n = *lock(&job.done);
                crate::meta_auth::note("download", &format!("ok {} ({n} bytes)", job.name));
            }
            Err(FetchFail::Paused) => {
                if job.cancelled.load(Ordering::SeqCst) {
                    *lock(&job.status) = JobStatus::Cancelled;
                } else {
                    *lock(&job.status) = JobStatus::Paused;
                }
                Self::save(&job);
            }
            Err(FetchFail::Cancelled) => {
                *lock(&job.status) = JobStatus::Cancelled;
                Self::save(&job);
            }
            Err(FetchFail::Error(e)) => {
                // A reqwest error includes the full URL (with
                // access_token): it is redacted before log/UI.
                let e = scrub(&e);
                *lock(&job.error) = e.clone();
                *lock(&job.status) = JobStatus::Error;
                Self::save(&job);
                crate::meta_auth::note(
                    "download",
                    &format!(
                        "error {}: {}",
                        job.name,
                        e.chars().take(160).collect::<String>()
                    ),
                );
            }
        }
    }

    fn fetch(client: &reqwest::blocking::Client, job: &Arc<JobInner>) -> Result<(), FetchFail> {
        use std::io::Read;
        if let Some(p) = job.dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| FetchFail::Error(e.to_string()))?;
        }
        let mut pb = job.dest.clone().into_os_string();
        pb.push(".part");
        let part = PathBuf::from(pb);
        let have: u64 = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let mut req = client.get(&job.url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let mut resp = req.send().map_err(|e| FetchFail::Error(e.to_string()))?;
        if job.cancelled.load(Ordering::SeqCst) {
            return Err(FetchFail::Cancelled);
        }
        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(FetchFail::Error(format!("HTTP {}", resp.status())));
        }
        let resumed = resp.status().as_u16() == 206 && have > 0;
        let (mut done, total) = if resumed {
            (have, have + resp.content_length().unwrap_or(0))
        } else {
            (0u64, resp.content_length().unwrap_or(0))
        };
        *lock(&job.total) = total;
        *lock(&job.done) = done;
        Self::save(job);
        let mut out = if resumed {
            std::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .map_err(|e| FetchFail::Error(e.to_string()))?
        } else {
            std::fs::File::create(&part).map_err(|e| FetchFail::Error(e.to_string()))?
        };
        let mut buf = vec![0u8; CHUNK];
        loop {
            if job.cancelled.load(Ordering::SeqCst) {
                return Err(FetchFail::Cancelled);
            }
            if job.paused.load(Ordering::SeqCst) {
                return Err(FetchFail::Paused);
            }
            match resp.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    use std::io::Write;
                    out.write_all(&buf[..n])
                        .map_err(|e| FetchFail::Error(e.to_string()))?;
                    done += n as u64;
                    *lock(&job.done) = done;
                    // Throttled: one write per second keeps restart progress
                    // meaningful without hitting SQLite for every chunk.
                    if lock(&job.saved_at).elapsed() >= Duration::from_secs(1) {
                        *lock(&job.saved_at) = Instant::now();
                        Self::save(job);
                    }
                }
                Err(e) => return Err(FetchFail::Error(e.to_string())),
            }
        }
        if job.cancelled.load(Ordering::SeqCst) {
            return Err(FetchFail::Cancelled);
        }
        if job.paused.load(Ordering::SeqCst) {
            return Err(FetchFail::Paused);
        }
        std::fs::rename(&part, &job.dest).map_err(|e| FetchFail::Error(e.to_string()))?;
        Ok(())
    }
}

enum FetchFail {
    Paused,
    Cancelled,
    Error(String),
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Hides the value of `access_token` in error messages (reqwest URLs).
fn scrub(msg: &str) -> String {
    const KEY: &str = "access_token=";
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(i) = rest.find(KEY) {
        out.push_str(&rest[..i + KEY.len()]);
        let tail = &rest[i + KEY.len()..];
        let end = tail.find(['&', ' ', ')', '"']).unwrap_or(tail.len());
        out.push_str("***");
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::scrub;
    use super::{DownloadManager, JobStatus};
    use crate::store::{download_save, downloads_remove, DownloadRow};

    #[test]
    fn scrub_hides_access_token() {
        let s = "error sending request for url (https://cdn.example?id=1&access_token=SECRET&x=2)";
        let out = scrub(s);
        assert!(!out.contains("SECRET"), "token leaked: {out}");
        assert!(out.contains("access_token=***"), "{out}");
        assert!(out.contains("x=2"), "{out}");
    }

    #[test]
    fn restores_history_and_marks_it_not_resumable() {
        let base = format!("test-restore-{}", std::process::id());
        let done = format!("{base}-done");
        let live = format!("{base}-live");
        download_save(&DownloadRow {
            id: done.clone(),
            name: "Done".into(),
            dest: "/tmp/done".into(),
            done: 5,
            total: 10,
            status: "done".into(),
            error: String::new(),
            created_at: 1,
        });
        download_save(&DownloadRow {
            id: live.clone(),
            name: "Live".into(),
            dest: "/tmp/live".into(),
            done: 1,
            total: 2,
            status: "downloading".into(),
            error: String::new(),
            created_at: 2,
        });

        let manager = DownloadManager::new();
        let snap = manager.snapshot();
        let restored_done = snap.iter().find(|j| j.id == done).expect("done restored");
        assert_eq!(restored_done.status, JobStatus::Done);
        assert!(!restored_done.resumable);
        let restored_live = snap.iter().find(|j| j.id == live).expect("live restored");
        assert_eq!(restored_live.status, JobStatus::Paused);
        assert!(!restored_live.resumable, "a restored URL is gone");

        downloads_remove(&done);
        downloads_remove(&live);
    }

    #[test]
    fn persists_completed_download() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("addr").port();
        let body = vec![7u8; 4096];
        let served = body.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut head = [0u8; 1024];
            let _ = socket.read(&mut head);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                served.len()
            )
            .ok();
            socket.write_all(&served).ok();
        });

        let dir = std::env::temp_dir().join(format!("qd-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let dest = dir.join("file.bin");
        let manager = std::sync::Arc::new(DownloadManager::new());
        let id = manager.add(
            &manager,
            "Test download".into(),
            format!("http://127.0.0.1:{port}/file"),
            dest.clone(),
        );

        let mut status = JobStatus::Queued;
        for _ in 0..100 {
            if let Some(job) = manager.snapshot().iter().find(|j| j.id == id) {
                status = job.status;
                if matches!(
                    status,
                    JobStatus::Done | JobStatus::Error | JobStatus::Cancelled
                ) {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let saved = crate::store::downloads_all()
            .into_iter()
            .find(|r| r.id == id);
        let written = std::fs::metadata(&dest).ok().map(|m| m.len());
        downloads_remove(&id);
        server.join().ok();
        std::fs::remove_dir_all(&dir).ok();

        assert_eq!(status, JobStatus::Done, "download must finish");
        let saved = saved.expect("completed download must be persisted");
        assert_eq!(saved.status, "done");
        assert_eq!(saved.done, body.len() as u64);
        assert_eq!(saved.total, body.len() as u64);
        assert_eq!(written, Some(body.len() as u64));
    }
}
