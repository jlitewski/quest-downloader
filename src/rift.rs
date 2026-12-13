//! PCVR (Rift) download via manifest + segments (PC client protocol).
//!
//! The direct ZIP 404s with tokens; the manifest requires a browser session
//! (cookies). Flow: manifest (ZIP with manifest.json) → segments
//! (deflate) → files at the destination.

use std::io::{Cursor, Read, Write};
use std::time::Duration;

use crate::error::{QdError, QdResult};
use crate::lang::m;

fn u64f(v: Option<&serde_json::Value>) -> u64 {
    v.and_then(|x| {
        x.as_u64()
            .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
    })
    .unwrap_or(0)
}

/// Downloads the Rift build to `dest_dir`. `cb(received, total)` = progress.
pub fn download_rift(
    dest_dir: &std::path::Path,
    binary_id: &str,
    cookie: &str,
    cb: &dyn Fn(u64, u64),
) -> QdResult<()> {
    let http = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) QD/1.0")
        .build()
        .map_err(|e| QdError::network("Rift", e))?;
    let mani_url =
        format!("https://securecdn.oculus.com/binaries/download/?id={binary_id}&get_manifest=1");
    let resp = http
        .get(&mani_url)
        .header("Cookie", cookie)
        .send()
        .map_err(|e| QdError::network("Rift manifest", e))?;
    let status = resp.status().as_u16();
    let bytes = resp
        .bytes()
        .map_err(|e| QdError::network("Rift manifest", e))?
        .to_vec();
    if status != 200 || bytes.len() < 4 || &bytes[0..2] != b"PK" {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(160)]).to_string();
        crate::meta_auth::note("rift", &format!("manifest HTTP {status}: {head}"));
        return Err(QdError::Http {
            context: m(
                &crate::cur_lang(),
                "Rift manifest (relink the browser session)",
                "Manifiesto Rift (reenlaza la sesión del navegador)",
            ),
            status,
        });
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| QdError::data(format!("Rift ZIP: {e}")))?;
    let mut manifest = String::new();
    for i in 0..zip.len() {
        let mut f = zip
            .by_index(i)
            .map_err(|e| QdError::data(format!("Rift ZIP: {e}")))?;
        if f.name().ends_with(".json") {
            f.read_to_string(&mut manifest)
                .map_err(|e| QdError::io("Rift manifest", e))?;
            break;
        }
    }
    if manifest.is_empty() {
        return Err(QdError::data(m(
            &crate::cur_lang(),
            "Empty Rift manifest.",
            "Manifiesto Rift vacío.",
        )));
    }
    let v: serde_json::Value = serde_json::from_str(&manifest)?;
    let files = v.get("files").and_then(|x| x.as_object()).ok_or_else(|| {
        let keys: Vec<String> = v
            .as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        crate::meta_auth::note(
            "rift",
            &format!("manifest without files: {}", keys.join(",")),
        );
        QdError::data(m(
            &crate::cur_lang(),
            "Rift manifest with unknown shape.",
            "Manifiesto Rift con forma desconocida.",
        ))
    })?;
    let total: u64 = files.values().map(|f| u64f(f.get("size"))).sum();
    let mut done = 0u64;
    cb(0, total);
    std::fs::create_dir_all(dest_dir).map_err(|e| QdError::io("Rift folder", e))?;
    for (rel, f) in files {
        if rel.contains("..") {
            continue;
        }
        let dest = dest_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| QdError::io("Rift folder", e))?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| QdError::io("Rift file", e))?;
        // Real shape (local manifests from the PC client):
        // segments: [[offset, sha256hex, comp_size], ...], segmentSize 10MB.
        let segs: Vec<String> = f
            .get("segments")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|s| {
                s.as_array()
                    .and_then(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str())
                            .find(|x| x.len() == 64)
                            .map(|x| x.to_string())
                    })
                    .or_else(|| {
                        if let Some(a) = s.as_str() {
                            if a.len() == 64 {
                                return Some(a.to_string());
                            }
                        }
                        None
                    })
            })
            .collect();
        for sha in segs {
            let url = format!(
                "https://securecdn.oculus.com/binaries/segment/?binary_id={binary_id}&segment_sha256={sha}"
            );
            let resp = http
                .get(&url)
                .header("Cookie", cookie)
                .send()
                .map_err(|e| QdError::network("Rift segment", e))?;
            if !resp.status().is_success() {
                return Err(QdError::Http {
                    context: "Rift segment".into(),
                    status: resp.status().as_u16(),
                });
            }
            let body = resp
                .bytes()
                .map_err(|e| QdError::network("Rift segment", e))?
                .to_vec();
            if body.len() < 2 {
                return Err(QdError::data(m(
                    &crate::cur_lang(),
                    "Empty Rift segment.",
                    "Segmento Rift vacío.",
                )));
            }
            let mut dec = flate2::read::DeflateDecoder::new(&body[2..]);
            let mut buf = Vec::new();
            dec.read_to_end(&mut buf)
                .map_err(|e| QdError::data(format!("Rift segment: {e}")))?;
            out.write_all(&buf)
                .map_err(|e| QdError::io("Rift file", e))?;
            done += buf.len() as u64;
            cb(done, total);
        }
    }
    Ok(())
}
