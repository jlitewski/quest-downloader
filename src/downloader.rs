//! Gestor de descargas con hilos: progreso, pausa, reanudación y cancelado.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use crate::lock::lock;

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
                JobStatus::Queued => "en cola",
                JobStatus::Downloading => "descargando",
                JobStatus::Paused => "pausada",
                JobStatus::Done => "hecha",
                JobStatus::Error => "error",
                JobStatus::Cancelled => "cancelada",
            },
        )
    }
}

pub struct JobSnapshot {
    pub id: String,
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub status: JobStatus,
    pub error: String,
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
}

pub struct DownloadManager {
    jobs: Mutex<HashMap<String, Arc<JobInner>>>,
    order: Mutex<Vec<String>>,
    client: reqwest::blocking::Client,
    next: Mutex<u64>,
}

impl DownloadManager {
    pub fn new() -> Self {
        Self {
            jobs: Mutex::new(HashMap::new()),
            order: Mutex::new(vec![]),
            client: reqwest::blocking::Client::builder()
                .timeout(None)
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
                .build()
                // Fallo fatal del backend TLS al arrancar; sin cliente no hay
                // descargas posibles y el resto de la app tampoco funcionaría.
                .expect("cliente HTTP de descargas"),
            next: Mutex::new(0),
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
        });
        lock(&self.jobs).insert(id.clone(), job.clone());
        lock(&self.order).push(id.clone());
        let mgr = Arc::clone(this);
        std::thread::spawn(move || Self::work(&mgr, job));
        id
    }

    pub fn pause(&self, id: &str) {
        if let Some(j) = lock(&self.jobs).get(id) {
            if *lock(&j.status) == JobStatus::Downloading {
                j.paused.store(true, Ordering::SeqCst);
                *lock(&j.status) = JobStatus::Paused;
            }
        }
    }

    /// Relanza el worker de un trabajo pausado/con error (reanuda por Range).
    pub fn resume_with(this: &Arc<Self>, id: &str) {
        let job = lock(&this.jobs).get(id).cloned();
        if let Some(j) = job {
            let st = *lock(&j.status);
            if st == JobStatus::Paused || st == JobStatus::Error {
                j.paused.store(false, Ordering::SeqCst);
                j.cancelled.store(false, Ordering::SeqCst);
                *lock(&j.status) = JobStatus::Queued;
                let mgr = Arc::clone(this);
                std::thread::spawn(move || Self::work(&mgr, j));
            }
        }
    }

    pub fn cancel(&self, id: &str) {
        if let Some(j) = lock(&self.jobs).get(id) {
            j.cancelled.store(true, Ordering::SeqCst);
            j.paused.store(false, Ordering::SeqCst);
            let st = *lock(&j.status);
            if matches!(
                st,
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Paused | JobStatus::Error
            ) {
                *lock(&j.status) = JobStatus::Cancelled;
            }
        }
    }

    pub fn snapshot(&self) -> Vec<JobSnapshot> {
        let jobs = lock(&self.jobs);
        let order = lock(&self.order);
        order
            .iter()
            .filter_map(|id| jobs.get(id))
            .map(|j| JobSnapshot {
                id: j.id.clone(),
                name: j.name.clone(),
                done: *lock(&j.done),
                total: *lock(&j.total),
                status: *lock(&j.status),
                error: lock(&j.error).clone(),
                dest: j.dest.clone(),
            })
            .collect()
    }

    fn work(mgr: &Arc<Self>, job: Arc<JobInner>) {
        if job.cancelled.load(Ordering::SeqCst) {
            return;
        }
        *lock(&job.status) = JobStatus::Downloading;
        crate::meta_auth::note(
            "descarga",
            &format!("inicio {} → {}", job.name, job.dest.display()),
        );
        match Self::fetch(&mgr.client, &job) {
            Ok(()) => {
                *lock(&job.status) = JobStatus::Done;
                let n = *lock(&job.done);
                crate::meta_auth::note("descarga", &format!("ok {} ({n} bytes)", job.name));
            }
            Err(FetchFail::Paused) => {
                if job.cancelled.load(Ordering::SeqCst) {
                    *lock(&job.status) = JobStatus::Cancelled;
                } else {
                    *lock(&job.status) = JobStatus::Paused;
                }
            }
            Err(FetchFail::Cancelled) => {
                *lock(&job.status) = JobStatus::Cancelled;
            }
            Err(FetchFail::Error(e)) => {
                // Un error de reqwest incluye la URL completa (con
                // access_token): se redacta antes de log/UI.
                let e = scrub(&e);
                *lock(&job.error) = e.clone();
                *lock(&job.status) = JobStatus::Error;
                crate::meta_auth::note(
                    "descarga",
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

/// Oculta el valor de `access_token` en mensajes de error (URLs de reqwest).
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

    #[test]
    fn scrub_hides_access_token() {
        let s = "error sending request for url (https://cdn.example?id=1&access_token=SECRET&x=2)";
        let out = scrub(s);
        assert!(!out.contains("SECRET"), "token filtrado: {out}");
        assert!(out.contains("access_token=***"), "{out}");
        assert!(out.contains("x=2"), "{out}");
    }
}
