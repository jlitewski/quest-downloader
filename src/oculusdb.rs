//! Public Meta Quest Store catalog (via OculusDB + public Store).

use serde_json::Value;
use std::time::Duration;

use crate::error::{QdError, QdResult};
use crate::lang::m;

const OCULUSDB: &str = "https://oculusdb.rui2015.me";
const OCAPI: &str = "https://www.meta.com/ocapi/graphql";
const ARTWORK_DOC: &str = "6549406941839522";
const TIMEOUT: u64 = 25;

fn client() -> &'static reqwest::blocking::Client {
    // A single pool for catalog and covers: previously each request created its
    // own client and repeated the TLS handshake.
    static HTTP: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(TIMEOUT))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) QD/1.0")
            .build()
            // Fatal TLS backend failure: without an HTTP client there is no catalog.
            .expect("OculusDB HTTP client")
    })
}

#[derive(Clone, Debug, Default)]
pub struct StoreApp {
    pub id: String,
    pub name: String,
    pub package: String,
    pub price: String,
    pub price_cents: Option<i64>,
    pub price_currency: String,
    pub size: String,
    pub size_bytes: Option<u64>,
    pub publisher: String,
    pub genres: String,
    pub store_url: String,
    pub image_url: String,
    pub platform: String, // "quest" | "rift" | ""
    pub owned: bool,
}

fn s(v: Option<&Value>) -> String {
    v.and_then(|x| x.as_str()).unwrap_or("").to_string()
}

pub fn search_store(query: &str, limit: usize) -> QdResult<Vec<StoreApp>> {
    let q: String = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("%20")
        .chars()
        .flat_map(|c| {
            if c.is_ascii_alphanumeric() || "-_.~%".contains(c) {
                vec![c]
            } else {
                format!("%{:02X}", c as u8).chars().collect::<Vec<_>>()
            }
        })
        .collect();
    if q.trim().is_empty() {
        return Ok(vec![]);
    }
    let raw: Value = client()
        .get(format!("{OCULUSDB}/api/v1/search/{q}"))
        .send()
        .map_err(|e| {
            QdError::network(
                m(
                    &crate::cur_lang(),
                    "OculusDB did not respond",
                    "OculusDB no respondió",
                ),
                e,
            )
        })?
        .json()?;
    let mut apps = vec![];
    for a in raw
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(limit)
    {
        let id = a
            .get("id")
            .map(|v| v.to_string().trim_matches('"').to_string())
            .unwrap_or_default();
        let canonical = s(a.get("canonicalName"));
        let store_url = if canonical.is_empty() {
            format!("https://www.meta.com/experiences/p/{id}")
        } else {
            format!("https://www.meta.com/experiences/{canonical}/{id}/")
        };
        let img = s(a.get("imageLink"));
        let image_url = if img.starts_with('/') {
            format!("{OCULUSDB}{img}")
        } else {
            img
        };
        let genres = a
            .get("genre_names")
            .and_then(|v| v.as_array())
            .map(|g| {
                g.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let raw_price = s(a.get("priceFormatted"));
        let (price_cents, price_currency) = if raw_price.is_empty() {
            (Some(0), String::new())
        } else {
            crate::units::parse_price(&raw_price)
        };
        let raw_size = s(a.get("requiredSpaceAdjustedFormatted"));
        let size = if raw_size.is_empty() || raw_size.starts_with('-') || raw_size == "?" {
            String::new()
        } else {
            raw_size
        };
        apps.push(StoreApp {
            id,
            name: a
                .get("displayName")
                .or_else(|| a.get("appName"))
                .and_then(|v| v.as_str())
                .map(|v| v.to_string())
                .unwrap_or_else(|| crate::tr(&crate::cur_lang(), "Unnamed")),
            package: s(a.get("packageName")),
            price: if raw_price.is_empty() {
                crate::tr(&crate::cur_lang(), "Free")
            } else {
                raw_price
            },
            price_cents,
            price_currency,
            size_bytes: crate::units::parse_size(&size),
            size,
            publisher: s(a.get("publisher_name")),
            genres,
            store_url,
            image_url,
            platform: match a.get("binaryType").and_then(|v| v.as_u64()) {
                Some(1) => "quest".into(),
                Some(2) => "rift".into(),
                _ => String::new(),
            },
            owned: false,
        });
    }
    Ok(apps)
}

/// Minimal record by id: type, binary, name and children (bundles).
#[derive(Clone, Debug, Default)]
pub struct OculusItem {
    pub otype: String,
    pub binary: u64,
    pub name: String,
    pub bundle: Vec<String>,
    pub size: String,
    pub size_bytes: Option<u64>,
}

pub fn fetch_item(id: &str) -> Option<OculusItem> {
    if id.trim().is_empty() {
        return None;
    }
    let v: Value = client()
        .get(format!("{OCULUSDB}/api/v1/id/{id}"))
        .send()
        .ok()?
        .json()
        .ok()?;
    if v.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        return None;
    }
    let name = v
        .get("displayName")
        .or_else(|| v.get("appName"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let mut bundle = vec![];
    if let Some(items) = v.get("bundle_items").and_then(|x| x.as_array()) {
        for it in items {
            if let Some(cid) = it.get("id").and_then(|x| x.as_str()) {
                if !cid.is_empty() {
                    bundle.push(cid.to_string());
                }
            }
        }
    }
    Some(OculusItem {
        otype: s(v.get("__OculusDBType")),
        binary: v.get("binaryType").and_then(|x| x.as_u64()).unwrap_or(0),
        name,
        bundle,
        size: {
            let raw = v
                .get("requiredSpaceAdjustedFormatted")
                .or_else(|| v.get("totalInstalledSpaceFormatted"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            if raw.is_empty() || raw.starts_with('-') || raw == "?" {
                String::new()
            } else {
                raw
            }
        },
        size_bytes: {
            let raw = v
                .get("requiredSpaceAdjustedFormatted")
                .or_else(|| v.get("totalInstalledSpaceFormatted"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            crate::units::parse_size(raw)
        },
    })
}

/// QSDB cover by id (predictable URL, no Meta limit).
pub fn qsdb_cover(id: &str, kind: &str) -> String {
    format!("https://queststoredb.com/media/{id}_{kind}.webp")
}

/// PC VR cross-buy according to QSDB? None = network down (retry later).
pub fn qsdb_has_crossbuy(id: &str) -> Option<bool> {
    if id.trim().is_empty() {
        return None;
    }
    let resp = client()
        .get(format!("https://queststoredb.com/game/x-{id}/"))
        .send()
        .ok()?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Some(false);
    }
    if !resp.status().is_success() {
        return None;
    }
    resp.text()
        .ok()
        .map(|h| h.contains("app-details-extra-has-cross-buy"))
}

pub fn artwork_list(app_id: &str) -> Vec<String> {
    let vars = serde_json::json!({ "itemId": app_id, "hmdType": "MONTEREY" }).to_string();
    let mut form = std::collections::HashMap::new();
    form.insert("doc_id", ARTWORK_DOC);
    form.insert("variables", vars.as_str());
    let item: Value = client()
        .post(OCAPI)
        .form(&form)
        .send()
        .ok()
        .and_then(|r| r.json().ok())
        .unwrap_or(Value::Null);
    let item = item
        .get("data")
        .and_then(|d| d.get("item"))
        .cloned()
        .unwrap_or(Value::Null);
    if item.get("id").and_then(|v| v.as_str()).unwrap_or("") != app_id {
        return vec![];
    }
    let mut urls = vec![];
    for k in [
        "cover_landscape_image",
        "hero",
        "cover_square_image",
        "icon_image",
    ] {
        if let Some(u) = item
            .get(k)
            .and_then(|v| v.get("uri"))
            .and_then(|v| v.as_str())
        {
            if !urls.contains(&u.to_string()) {
                urls.push(u.to_string());
            }
        }
    }
    urls
}

pub fn download_cover(url: &str) -> QdResult<Vec<u8>> {
    let resp = client().get(url).send().map_err(|e| {
        QdError::network(
            m(
                &crate::cur_lang(),
                "Could not download the cover",
                "No se pudo descargar la carátula",
            ),
            e,
        )
    })?;
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !ct.contains("image") {
        return Err(QdError::message("not an image"));
    }
    let data = resp
        .bytes()
        .map_err(|e| QdError::network("cover", e))?
        .to_vec();
    if data.len() < 2000 {
        return Err(QdError::message("empty"));
    }
    Ok(data)
}

pub fn save_json(path: &std::path::Path, app: &StoreApp) {
    let v = serde_json::json!({
        "id": app.id, "name": app.name, "package": app.package,
        "price": app.price, "price_cents": app.price_cents, "price_currency": app.price_currency,
        "size": app.size, "size_bytes": app.size_bytes, "publisher": app.publisher,
        "genres": app.genres, "store_url": app.store_url, "platform": app.platform,
    });
    std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new("."))).ok();
    std::fs::write(path, serde_json::to_string_pretty(&v).unwrap_or_default()).ok();
}
