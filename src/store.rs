//! Local persistence (sqlite): versioned schema, settings and library.

use rusqlite::{params, Connection};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};

use crate::lock::lock;

pub fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn writable(dir: &PathBuf) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".qd_write_test");
    if std::fs::write(&probe, b"1").is_err() {
        return false;
    }
    std::fs::remove_file(&probe).ok();
    true
}

/// Restricts a directory to `0700` (Unix). Does nothing on Windows.
pub(crate) fn secure_dir(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Restricts a file to `0600` (Unix). Does nothing on Windows.
pub(crate) fn secure_file(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `$VAR` if it exists; otherwise `$HOME/<fallback>`.
fn xdg_dir(var: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(var).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    home_dir().map(|h| h.join(fallback))
}

fn user_base() -> PathBuf {
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(dir).join("QD");
    }
    // Linux/macOS: XDG data dir or ~/.local/share.
    xdg_dir("XDG_DATA_HOME", ".local/share")
        .unwrap_or_else(base_dir)
        .join("QD")
}

/// Next to the EXE if it is writable; otherwise (e.g. `C:\Program Files`),
/// in `%LOCALAPPDATA%\QD` or `$XDG_DATA_HOME/QD`.
pub fn portable_base() -> PathBuf {
    use std::sync::OnceLock;
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let exe = base_dir();
        let base = if writable(&exe.join("data")) && writable(&exe.join("Downloads")) {
            exe
        } else {
            user_base()
        };
        // The data directory stores tokens, the database and the web profile.
        std::fs::create_dir_all(base.join("data")).ok();
        secure_dir(&base.join("data"));
        base
    })
    .clone()
}

/// `true` if the data lives next to the executable instead of in XDG.
pub fn is_portable() -> bool {
    portable_base() == base_dir()
}

pub fn app_dir() -> PathBuf {
    portable_base().join("data")
}

/// Regenerable cache (covers). In portable mode it stays next to the data.
pub fn cache_root() -> PathBuf {
    if is_portable() || cfg!(windows) {
        app_dir()
    } else {
        xdg_dir("XDG_CACHE_HOME", ".cache")
            .map(|p| p.join("QD"))
            .unwrap_or_else(app_dir)
    }
}

/// Logs and non-essential state.
pub fn state_root() -> PathBuf {
    if is_portable() || cfg!(windows) {
        portable_base()
    } else {
        match xdg_dir("XDG_STATE_HOME", ".local/state") {
            Some(dir) => {
                let dir = dir.join("QD");
                std::fs::create_dir_all(&dir).ok();
                secure_dir(&dir);
                dir
            }
            None => app_dir(),
        }
    }
}

/// User's downloads folder (`XDG_DOWNLOAD_DIR` or `~/Downloads`).
fn xdg_download_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let cfg = xdg_dir("XDG_CONFIG_HOME", ".config")?.join("user-dirs.dirs");
    let raw = std::fs::read_to_string(cfg).ok()?;
    let home = home_dir()?;
    for line in raw.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("XDG_DOWNLOAD_DIR=") else {
            continue;
        };
        let val = rest.trim().trim_matches('"');
        if val.is_empty() {
            return None;
        }
        let expanded = val.replace("$HOME", &home.display().to_string());
        let path = PathBuf::from(expanded);
        if path.is_absolute() {
            return Some(path);
        }
    }
    let downloads = home.join("Downloads");
    downloads.is_dir().then_some(downloads)
}

pub fn download_dir() -> PathBuf {
    if is_portable() || cfg!(windows) {
        portable_base().join("Downloads")
    } else {
        match xdg_download_dir() {
            Some(dir) => dir.join("QD"),
            None => portable_base().join("Downloads"),
        }
    }
}

/// Renames `datos/`→`data/` and `Descargas/`→`Downloads/` keeping the contents.
pub fn migrate_dirs() {
    for base in [base_dir(), user_base()] {
        for (old, new) in [("datos", "data"), ("Descargas", "Downloads")] {
            let o = base.join(old);
            let n = base.join(new);
            if o.exists() && !n.exists() {
                std::fs::rename(&o, &n).ok();
            }
        }
    }
}

pub fn covers_dir() -> PathBuf {
    cache_root().join("covers_v2")
}

/// Maximum number of idle connections kept for reuse.
const MAX_IDLE: usize = 8;

/// Minimal SQLite connection pool.
///
/// Opening a connection per operation repeated the handshake, the PRAGMAs and
/// the schema validation. Here they are recycled between calls (WAL allows
/// concurrent readers) and the schema is migrated only once per process.
struct Pool {
    db: PathBuf,
    idle: Mutex<Vec<Connection>>,
    ready: AtomicBool,
    init: Mutex<()>,
}

impl Pool {
    fn new(db: PathBuf) -> Self {
        if let Some(dir) = db.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        Self {
            db,
            idle: Mutex::new(Vec::new()),
            ready: AtomicBool::new(false),
            init: Mutex::new(()),
        }
    }

    fn checkout(&self) -> rusqlite::Result<PooledConnection<'_>> {
        let mut cx = match lock(&self.idle).pop() {
            Some(cx) => cx,
            None => open_connection(&self.db)?,
        };
        self.migrate(&mut cx)?;
        Ok(PooledConnection {
            pool: self,
            conn: Some(cx),
        })
    }

    /// Creates/updates the schema only once; the remaining connections already see it.
    fn migrate(&self, cx: &mut Connection) -> rusqlite::Result<()> {
        if self.ready.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = lock(&self.init);
        if !self.ready.load(Ordering::Acquire) {
            if let Err(e) = init_schema(cx) {
                crate::meta_auth::note("db", &format!("schema migration failed: {e}"));
                return Err(e);
            }
            self.ready.store(true, Ordering::Release);
        }
        Ok(())
    }
}

/// Connection borrowed from the pool; returns it on drop.
struct PooledConnection<'a> {
    pool: &'a Pool,
    conn: Option<Connection>,
}

impl std::ops::Deref for PooledConnection<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        // INVARIANT: `conn` is only emptied in `Drop`.
        self.conn.as_ref().expect("active connection")
    }
}

impl std::ops::DerefMut for PooledConnection<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("active connection")
    }
}

impl Drop for PooledConnection<'_> {
    fn drop(&mut self) {
        let Some(cx) = self.conn.take() else { return };
        let mut idle = lock(&self.pool.idle);
        if idle.len() < MAX_IDLE {
            idle.push(cx);
        }
    }
}

fn open_connection(db: &std::path::Path) -> rusqlite::Result<Connection> {
    let cx = Connection::open(db)?;
    {
        static SECURED: OnceLock<()> = OnceLock::new();
        SECURED.get_or_init(|| secure_file(db));
    }
    // Best effort: a read-only DB must remain readable.
    let _ = cx.busy_timeout(std::time::Duration::from_secs(5));
    let _: rusqlite::Result<String> = cx.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0));
    let _ = cx.pragma_update(None, "synchronous", "NORMAL");
    Ok(cx)
}

/// Schema version stored in `PRAGMA user_version`.
///
/// V1 was the original ad-hoc schema (no version marker). V2 moves the library
/// metadata out of the `data` JSON blob into real columns, adds timestamps and
/// indexes, and lets refreshes preserve enriched fields. V3 adds numeric
/// size/price columns and a persisted download history.
///
/// Migration steps are append-only: bump this constant and add a new
/// `if version < N { migrate_vN(&tx)?; }` branch. Never edit an existing step,
/// because it has already run on user databases.
const SCHEMA_VERSION: i64 = 3;

/// Creates or upgrades the schema in one transaction.
fn init_schema(cx: &mut Connection) -> rusqlite::Result<()> {
    let version: i64 = cx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    if version > SCHEMA_VERSION {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
            Some(format!(
                "database schema v{version} is newer than supported v{SCHEMA_VERSION}"
            )),
        ));
    }
    let tx = cx.transaction()?;
    if version < 1 {
        migrate_v1(&tx)?;
    }
    if version < 2 {
        migrate_v2(&tx)?;
    }
    if version < 3 {
        migrate_v3(&tx)?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()
}

/// V1: original schema plus the columns added after the first release.
fn migrate_v1(cx: &Connection) -> rusqlite::Result<()> {
    cx.execute_batch(
        "CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT);
         CREATE TABLE IF NOT EXISTS library(
            id TEXT PRIMARY KEY, name TEXT, package TEXT, price TEXT,
            size TEXT, publisher TEXT, store_url TEXT, added INTEGER,
            owned INTEGER DEFAULT 0, verified_at INTEGER DEFAULT 0,
            data TEXT DEFAULT '', art_url TEXT DEFAULT '');",
    )?;
    let cols: Vec<String> = cx
        .prepare("PRAGMA table_info(library)")?
        .query_map([], |r| r.get(1))?
        .collect::<rusqlite::Result<_>>()?;
    for (name, ddl) in [
        (
            "owned",
            "ALTER TABLE library ADD COLUMN owned INTEGER DEFAULT 0",
        ),
        (
            "verified_at",
            "ALTER TABLE library ADD COLUMN verified_at INTEGER DEFAULT 0",
        ),
        (
            "data",
            "ALTER TABLE library ADD COLUMN data TEXT DEFAULT ''",
        ),
        (
            "art_url",
            "ALTER TABLE library ADD COLUMN art_url TEXT DEFAULT ''",
        ),
    ] {
        if !cols.iter().any(|c| c == name) {
            cx.execute_batch(ddl)?;
        }
    }
    Ok(())
}

/// A V1 library row, before its `data` JSON is unpacked into columns.
struct LegacyGame {
    id: String,
    name: String,
    package: String,
    price: String,
    size: String,
    publisher: String,
    store_url: String,
    owned: i64,
    verified_at: i64,
    data: String,
    art_url: String,
    added: i64,
}

fn json_text(data: &str, key: &str) -> String {
    serde_json::from_str::<Value>(data)
        .ok()
        .and_then(|v| v.get(key).and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

fn json_flag(data: &str, key: &str) -> Option<bool> {
    match serde_json::from_str::<Value>(data).ok()?.get(key)? {
        Value::String(s) if s == "true" => Some(true),
        Value::String(s) if s == "false" => Some(false),
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

/// V2: typed metadata columns, timestamps and indexes.
fn migrate_v2(cx: &Connection) -> rusqlite::Result<()> {
    let cols: Vec<String> = cx
        .prepare("PRAGMA table_info(library)")?
        .query_map([], |r| r.get(1))?
        .collect::<rusqlite::Result<_>>()?;
    if cols.iter().any(|c| c == "data") {
        // Collect first: the table cannot be rebuilt while this cursor is open.
        let legacy: Vec<LegacyGame> = cx
            .prepare(
                "SELECT id,name,package,price,size,publisher,store_url,owned,verified_at,data,art_url,added
                 FROM library",
            )?
            .query_map([], |r| {
                Ok(LegacyGame {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    package: r.get(2)?,
                    price: r.get(3)?,
                    size: r.get(4)?,
                    publisher: r.get(5)?,
                    store_url: r.get(6)?,
                    owned: r.get(7)?,
                    verified_at: r.get(8)?,
                    data: r.get(9)?,
                    art_url: r.get(10)?,
                    added: r.get(11)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        cx.execute_batch(
            "DROP TABLE IF EXISTS library_new;
             CREATE TABLE library_new(
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                package TEXT NOT NULL DEFAULT '',
                price TEXT NOT NULL DEFAULT '',
                size TEXT NOT NULL DEFAULT '',
                publisher TEXT NOT NULL DEFAULT '',
                store_url TEXT NOT NULL DEFAULT '',
                platform TEXT NOT NULL DEFAULT '',
                genres TEXT NOT NULL DEFAULT '',
                image_url TEXT NOT NULL DEFAULT '',
                art_url TEXT NOT NULL DEFAULT '',
                xbuy INTEGER CHECK (xbuy IN (0, 1)),
                owned INTEGER NOT NULL DEFAULT 0 CHECK (owned IN (0, 1)),
                verified_at INTEGER NOT NULL DEFAULT 0,
                added_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0);",
        )?;
        {
            let mut insert = cx.prepare(
                "INSERT INTO library_new
                    (id,name,package,price,size,publisher,store_url,platform,genres,
                     image_url,art_url,xbuy,owned,verified_at,added_at,updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            )?;
            let t = now();
            for g in &legacy {
                let mut art_url = g.art_url.clone();
                if art_url.is_empty() {
                    art_url = json_text(&g.data, "art_url");
                }
                let added_at = if g.added > 0 { g.added } else { t };
                insert.execute(params![
                    g.id,
                    g.name,
                    g.package,
                    g.price,
                    g.size,
                    g.publisher,
                    g.store_url,
                    json_text(&g.data, "platform"),
                    json_text(&g.data, "genres"),
                    json_text(&g.data, "image_url"),
                    art_url,
                    json_flag(&g.data, "xbuy"),
                    g.owned,
                    g.verified_at,
                    added_at,
                    added_at,
                ])?;
            }
        }
        cx.execute_batch(
            "DROP TABLE library;
             ALTER TABLE library_new RENAME TO library;",
        )?;
    }
    cx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_library_name ON library(name COLLATE NOCASE);
         CREATE INDEX IF NOT EXISTS idx_library_platform ON library(platform);",
    )?;
    Ok(())
}

/// V3: numeric metadata columns and persisted download history.
fn migrate_v3(cx: &Connection) -> rusqlite::Result<()> {
    cx.execute_batch(
        "ALTER TABLE library ADD COLUMN size_bytes INTEGER;
         ALTER TABLE library ADD COLUMN price_cents INTEGER;
         ALTER TABLE library ADD COLUMN price_currency TEXT NOT NULL DEFAULT '';
         CREATE TABLE IF NOT EXISTS downloads(
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL DEFAULT '',
            dest TEXT NOT NULL DEFAULT '',
            done INTEGER NOT NULL DEFAULT 0,
            total INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'queued',
            error TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS idx_downloads_created ON downloads(created_at);",
    )?;
    // Backfill numeric values from the formatted strings already stored.
    let rows: Vec<(String, String, String)> = cx
        .prepare("SELECT id,price,size FROM library")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    {
        let mut update = cx.prepare(
            "UPDATE library SET size_bytes=?, price_cents=?, price_currency=? WHERE id=?",
        )?;
        for (id, price, size) in &rows {
            let (cents, currency) = crate::units::parse_price(price);
            update.execute(params![crate::units::parse_size(size), cents, currency, id])?;
        }
    }
    Ok(())
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool::new(app_dir().join("data.db")))
}

fn conn() -> rusqlite::Result<PooledConnection<'static>> {
    pool().checkout()
}

/// Known settings keys.
///
/// An enum prevents typo keys from silently creating separate entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Lang,
    MetaName,
    MetaUserId,
    SrvToken,
    WebCookiesAt,
}

impl Setting {
    fn key(self) -> &'static str {
        match self {
            Setting::Lang => "lang",
            Setting::MetaName => "meta_name",
            Setting::MetaUserId => "meta_user_id",
            Setting::SrvToken => "srv_token",
            Setting::WebCookiesAt => "web_cookies_at",
        }
    }
}

pub fn get(setting: Setting) -> String {
    conn()
        .and_then(|cx| {
            cx.query_row("SELECT v FROM settings WHERE k=?", [setting.key()], |r| {
                r.get::<_, String>(0)
            })
        })
        .unwrap_or_default()
}

pub fn set(setting: Setting, value: &str) {
    if let Ok(cx) = conn() {
        cx.execute(
            "INSERT OR REPLACE INTO settings(k,v) VALUES(?,?)",
            params![setting.key(), value],
        )
        .ok();
    }
}

pub fn set_u64(setting: Setting, value: u64) {
    set(setting, &value.to_string());
}

#[derive(Clone, Debug, Default)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub package: String,
    pub price: String,
    /// Price in hundredths when it could be parsed from `price`.
    pub price_cents: Option<i64>,
    /// Currency symbol or ISO code found in `price`, if any.
    pub price_currency: String,
    pub size: String,
    /// Size in bytes when it could be parsed from `size`.
    pub size_bytes: Option<u64>,
    pub publisher: String,
    pub store_url: String,
    pub platform: String,
    pub genres: String,
    pub image_url: String,
    pub art_url: String,
    /// Cross-buy check: `None` unknown, `Some(false)` no, `Some(true)` yes.
    pub xbuy: Option<bool>,
    pub owned: bool,
    pub verified_at: i64,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Inserts a game or refreshes it.
///
/// Existing non-empty fields are kept when the incoming value is empty, so a
/// partial refresh (sync, import, a platform check) never wipes enriched data
/// (price, size, cover, genres, platform, cross-buy). Ownership is sticky and
/// `added_at` never changes; `updated_at` always tracks the write.
fn upsert_game(cx: &Connection, game: &Game) {
    let t = now();
    // Any caller that only supplied formatted strings still gets numeric
    // columns; a partial refresh keeps the previous numbers via COALESCE.
    let size_bytes = game
        .size_bytes
        .or_else(|| crate::units::parse_size(&game.size));
    let (parsed_cents, parsed_currency) = crate::units::parse_price(&game.price);
    let price_cents = game.price_cents.or(parsed_cents);
    let price_currency = if game.price_currency.is_empty() {
        parsed_currency
    } else {
        game.price_currency.clone()
    };
    cx.execute(
        "INSERT INTO library
            (id,name,package,price,size,publisher,store_url,platform,genres,
             image_url,art_url,xbuy,owned,verified_at,added_at,updated_at,
             size_bytes,price_cents,price_currency)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
         ON CONFLICT(id) DO UPDATE SET
            name = CASE WHEN excluded.name <> '' THEN excluded.name ELSE library.name END,
            package = CASE WHEN excluded.package <> '' THEN excluded.package ELSE library.package END,
            price = CASE WHEN excluded.price <> '' THEN excluded.price ELSE library.price END,
            size = CASE WHEN excluded.size <> '' THEN excluded.size ELSE library.size END,
            publisher = CASE WHEN excluded.publisher <> '' THEN excluded.publisher ELSE library.publisher END,
            store_url = CASE WHEN excluded.store_url <> '' THEN excluded.store_url ELSE library.store_url END,
            platform = CASE WHEN excluded.platform <> '' THEN excluded.platform ELSE library.platform END,
            genres = CASE WHEN excluded.genres <> '' THEN excluded.genres ELSE library.genres END,
            image_url = CASE WHEN excluded.image_url <> '' THEN excluded.image_url ELSE library.image_url END,
            art_url = CASE WHEN excluded.art_url <> '' THEN excluded.art_url ELSE library.art_url END,
            xbuy = COALESCE(excluded.xbuy, library.xbuy),
            owned = MAX(library.owned, excluded.owned),
            verified_at = MAX(library.verified_at, excluded.verified_at),
            added_at = library.added_at,
            updated_at = excluded.updated_at,
            size_bytes = COALESCE(excluded.size_bytes, library.size_bytes),
            price_cents = COALESCE(excluded.price_cents, library.price_cents),
            price_currency = CASE WHEN excluded.price_currency <> ''
                                  THEN excluded.price_currency ELSE library.price_currency END",
        params![
            game.id,
            game.name,
            game.package,
            game.price,
            game.size,
            game.publisher,
            game.store_url,
            game.platform,
            game.genres,
            game.image_url,
            game.art_url,
            game.xbuy,
            game.owned as i64,
            game.verified_at,
            t,
            t,
            size_bytes,
            price_cents,
            price_currency
        ],
    )
    .ok();
}

pub fn library_add(game: &Game) {
    if let Ok(cx) = conn() {
        upsert_game(&cx, game);
    }
}

/// Batch insert/update with a single connection and transaction.
///
/// Each `conn()` validates the schema; with hundreds of rows, opening a
/// connection per game blocked the UI for seconds.
pub fn library_add_batch(games: &[Game]) {
    if games.is_empty() {
        return;
    }
    let Ok(mut cx) = conn() else { return };
    let Ok(tx) = cx.transaction() else { return };
    for game in games {
        upsert_game(&tx, game);
    }
    tx.commit().ok();
}

/// Marks ownership in batch with a single connection and transaction.
pub fn library_set_owned_batch(ids: &[String], owned: bool) {
    if ids.is_empty() {
        return;
    }
    let Ok(mut cx) = conn() else { return };
    let Ok(tx) = cx.transaction() else { return };
    let t = now();
    for id in ids {
        tx.execute(
            "UPDATE library SET owned=?, verified_at=?, updated_at=? WHERE id=?",
            params![owned as i64, t, t, id],
        )
        .ok();
    }
    tx.commit().ok();
}

pub fn library_set_platform(app_id: &str, platform: &str) {
    if let Ok(cx) = conn() {
        cx.execute(
            "UPDATE library SET platform=?, updated_at=? WHERE id=?",
            params![platform, now(), app_id],
        )
        .ok();
    }
}

/// Stores the cross-buy result; `None` clears it back to unknown.
pub fn library_set_xbuy(app_id: &str, xbuy: Option<bool>) {
    if let Ok(cx) = conn() {
        cx.execute(
            "UPDATE library SET xbuy=?, updated_at=? WHERE id=?",
            params![xbuy, now(), app_id],
        )
        .ok();
    }
}

pub fn library_all() -> Vec<Game> {
    let Ok(cx) = conn() else { return vec![] };
    let mut st = match cx.prepare(
        "SELECT id,name,package,price,size,publisher,store_url,platform,genres,
                image_url,art_url,xbuy,owned,verified_at,size_bytes,price_cents,price_currency
         FROM library ORDER BY name COLLATE NOCASE",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    st.query_map([], |r| {
        Ok(Game {
            id: r.get(0)?,
            name: r.get(1)?,
            package: r.get(2)?,
            price: r.get(3)?,
            size: r.get(4)?,
            publisher: r.get(5)?,
            store_url: r.get(6)?,
            platform: r.get(7)?,
            genres: r.get(8)?,
            image_url: r.get(9)?,
            art_url: r.get(10)?,
            xbuy: r.get::<_, Option<i64>>(11)?.map(|v| v != 0),
            owned: r.get::<_, i64>(12)? == 1,
            verified_at: r.get(13)?,
            size_bytes: r.get::<_, Option<i64>>(14)?.map(|v| v.max(0) as u64),
            price_cents: r.get(15)?,
            price_currency: r.get(16)?,
        })
    })
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

pub fn library_remove(app_id: &str) {
    if let Ok(cx) = conn() {
        cx.execute("DELETE FROM library WHERE id=?", [app_id]).ok();
    }
}

pub fn library_clear() {
    if let Ok(cx) = conn() {
        cx.execute("DELETE FROM library", []).ok();
    }
}

/// One persisted download.
///
/// The URL is deliberately not stored: Meta CDN links are signed, expire, and
/// would duplicate a secret in the database. A restored unfinished job stays
/// visible as paused history and resumes from the game card with a fresh link.
#[derive(Clone, Debug, Default)]
pub struct DownloadRow {
    pub id: String,
    pub name: String,
    pub dest: String,
    pub done: u64,
    pub total: u64,
    pub status: String,
    pub error: String,
    pub created_at: i64,
}

pub fn download_save(row: &DownloadRow) {
    if let Ok(cx) = conn() {
        cx.execute(
            "INSERT INTO downloads
                (id,name,dest,done,total,status,error,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                dest = excluded.dest,
                done = excluded.done,
                total = excluded.total,
                status = excluded.status,
                error = excluded.error,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.name,
                row.dest,
                row.done as i64,
                row.total as i64,
                row.status,
                row.error,
                row.created_at,
                now()
            ],
        )
        .ok();
    }
}

pub fn downloads_all() -> Vec<DownloadRow> {
    let Ok(cx) = conn() else { return vec![] };
    let mut st = match cx.prepare(
        "SELECT id,name,dest,done,total,status,error,created_at
         FROM downloads ORDER BY created_at, id",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    st.query_map([], |r| {
        Ok(DownloadRow {
            id: r.get(0)?,
            name: r.get(1)?,
            dest: r.get(2)?,
            done: r.get::<_, i64>(3)?.max(0) as u64,
            total: r.get::<_, i64>(4)?.max(0) as u64,
            status: r.get(5)?,
            error: r.get(6)?,
            created_at: r.get(7)?,
        })
    })
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

#[cfg(test)]
pub fn downloads_remove(id: &str) {
    if let Ok(cx) = conn() {
        cx.execute("DELETE FROM downloads WHERE id=?", [id]).ok();
    }
}

/// Keeps the newest `keep` finished/cancelled/failed rows; active rows stay.
pub fn downloads_prune(keep: usize) {
    if let Ok(cx) = conn() {
        cx.execute(
            "DELETE FROM downloads
             WHERE status IN ('done','cancelled','error')
               AND id NOT IN (
                   SELECT id FROM downloads
                   WHERE status IN ('done','cancelled','error')
                   ORDER BY updated_at DESC, id DESC LIMIT ?1
               )",
            params![keep as i64],
        )
        .ok();
    }
}

/// Counts and schema version used by `--probe-db`.
pub struct DbInfo {
    pub version: i64,
    pub games: i64,
    pub downloads: i64,
    pub settings: i64,
}

pub fn db_info() -> rusqlite::Result<DbInfo> {
    let cx = conn()?;
    let count = |table: &str| -> rusqlite::Result<i64> {
        cx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
    };
    Ok(DbInfo {
        version: cx.query_row("PRAGMA user_version", [], |r| r.get(0))?,
        games: count("library")?,
        downloads: count("downloads")?,
        settings: count("settings")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_recycles_connections() {
        let dir = std::env::temp_dir().join(format!("qd-pool-{}", std::process::id()));
        let pool = Pool::new(dir.join("pool.db"));

        let cx = pool.checkout().expect("connection");
        let one: i64 = cx.query_row("SELECT 1", [], |r| r.get(0)).expect("query");
        drop(cx);

        assert_eq!(one, 1);
        assert_eq!(
            lock(&pool.idle).len(),
            1,
            "the connection must return to the pool"
        );
        drop(pool);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn batch_upsert_marks_owned() {
        let id = format!("test-pool-{}", std::process::id());
        library_add_batch(&[Game {
            id: id.clone(),
            name: "Test Pool".to_string(),
            ..Game::default()
        }]);
        library_set_owned_batch(std::slice::from_ref(&id), true);
        let row = library_all().into_iter().find(|g| g.id == id);
        library_remove(&id);
        assert!(
            row.is_some_and(|g| g.owned),
            "the test row must exist and be owned"
        );
    }

    #[test]
    fn migrates_v1_rows_into_typed_columns() {
        let dir = std::env::temp_dir().join(format!("qd-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let db = dir.join("v1.db");
        let mut cx = open_connection(&db).expect("open");

        // Legacy V1 schema, as shipped before user_version existed.
        cx.execute_batch(
            "CREATE TABLE library(
                id TEXT PRIMARY KEY, name TEXT, package TEXT, price TEXT,
                size TEXT, publisher TEXT, store_url TEXT, added INTEGER,
                owned INTEGER DEFAULT 0, verified_at INTEGER DEFAULT 0,
                data TEXT DEFAULT '', art_url TEXT DEFAULT '');",
        )
        .unwrap();
        cx.execute(
            "INSERT INTO library VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                "42",
                "Rift Game",
                "com.x",
                "$9.99",
                "1.2 GB",
                "Pub",
                "https://store",
                100,
                1,
                200,
                r#"{"genres":"Action","image_url":"https://img","platform":"rift","xbuy":"true"}"#,
                ""
            ],
        )
        .unwrap();

        init_schema(&mut cx).expect("migrate");
        let version: i64 = cx
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);

        let cols: Vec<String> = cx
            .prepare("PRAGMA table_info(library)")
            .unwrap()
            .query_map([], |r| r.get(1))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(!cols.iter().any(|c| c == "data"), "v2 drops the JSON blob");

        let (platform, genres, image_url): (String, String, String) = cx
            .query_row(
                "SELECT platform,genres,image_url FROM library WHERE id='42'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(platform, "rift");
        assert_eq!(genres, "Action");
        assert_eq!(image_url, "https://img");

        let (xbuy, owned, verified_at, added_at): (Option<i64>, i64, i64, i64) = cx
            .query_row(
                "SELECT xbuy,owned,verified_at,added_at FROM library WHERE id='42'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(xbuy, Some(1));
        assert_eq!(owned, 1);
        assert_eq!(verified_at, 200);
        assert_eq!(added_at, 100);

        let (size_bytes, price_cents, price_currency): (Option<i64>, Option<i64>, String) = cx
            .query_row(
                "SELECT size_bytes,price_cents,price_currency FROM library WHERE id='42'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(size_bytes, Some(1288490189));
        assert_eq!(price_cents, Some(999));
        assert_eq!(price_currency, "$");

        let downloads: i64 = cx
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='downloads'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(downloads, 1, "v3 creates the download history table");

        init_schema(&mut cx).expect("second migrate is a no-op");
        drop(cx);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn upsert_preserves_enriched_fields() {
        let dir = std::env::temp_dir().join(format!("qd-upsert-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let pool = Pool::new(dir.join("upsert.db"));
        let cx = pool.checkout().expect("connection");
        let id = "upsert-1".to_string();

        upsert_game(
            &cx,
            &Game {
                id: id.clone(),
                name: "First".into(),
                package: "com.x".into(),
                price: "$9.99".into(),
                price_cents: None,
                price_currency: String::new(),
                size: "1.2 GB".into(),
                size_bytes: None,
                publisher: "Pub".into(),
                store_url: "https://store".into(),
                platform: "quest".into(),
                genres: "Action".into(),
                image_url: "https://img".into(),
                art_url: "https://art".into(),
                xbuy: Some(true),
                owned: true,
                verified_at: 7,
            },
        );
        // A sparse refresh (sync/import) must not wipe the enriched fields.
        upsert_game(
            &cx,
            &Game {
                id: id.clone(),
                name: "Renamed".into(),
                ..Game::default()
            },
        );

        let (name, price, size): (String, String, String) = cx
            .query_row(
                "SELECT name,price,size FROM library WHERE id=?",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(name, "Renamed");
        assert_eq!(price, "$9.99");
        assert_eq!(size, "1.2 GB");

        let (genres, platform, image_url, art_url): (String, String, String, String) = cx
            .query_row(
                "SELECT genres,platform,image_url,art_url FROM library WHERE id=?",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(genres, "Action");
        assert_eq!(platform, "quest");
        assert_eq!(image_url, "https://img");
        assert_eq!(art_url, "https://art");

        let (size_bytes, price_cents, price_currency): (Option<i64>, Option<i64>, String) = cx
            .query_row(
                "SELECT size_bytes,price_cents,price_currency FROM library WHERE id=?",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(size_bytes, Some(1288490189));
        assert_eq!(price_cents, Some(999));
        assert_eq!(price_currency, "$");

        let (xbuy, owned, verified_at, added_at): (Option<i64>, i64, i64, i64) = cx
            .query_row(
                "SELECT xbuy,owned,verified_at,added_at FROM library WHERE id=?",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(xbuy, Some(1));
        assert_eq!(owned, 1);
        assert_eq!(verified_at, 7);

        upsert_game(
            &cx,
            &Game {
                id: id.clone(),
                name: "Again".into(),
                ..Game::default()
            },
        );
        let added_later: i64 = cx
            .query_row("SELECT added_at FROM library WHERE id=?", [&id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(added_at, added_later, "added_at must not move");

        drop(cx);
        drop(pool);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn download_rows_roundtrip() {
        let id = format!("test-download-{}", std::process::id());
        let row = DownloadRow {
            id: id.clone(),
            name: "Test".into(),
            dest: "/tmp/test.apk".into(),
            done: 10,
            total: 100,
            status: "paused".into(),
            error: String::new(),
            created_at: 123,
        };
        download_save(&row);
        let saved = downloads_all().into_iter().find(|r| r.id == id);
        assert!(
            saved.is_some_and(|r| r.done == 10 && r.total == 100 && r.status == "paused"),
            "the saved row must be readable"
        );

        download_save(&DownloadRow {
            done: 100,
            status: "done".into(),
            ..row
        });
        let saved = downloads_all().into_iter().find(|r| r.id == id);
        assert!(
            saved.is_some_and(|r| r.done == 100 && r.status == "done" && r.created_at == 123),
            "saving again must update in place and keep created_at"
        );

        downloads_remove(&id);
        assert!(!downloads_all().iter().any(|r| r.id == id));
    }
}
