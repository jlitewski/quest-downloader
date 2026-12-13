//! Persistencia local (sqlite): ajustes, biblioteca y descargas.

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

/// Restringe un directorio a `0700` (Unix). En Windows no hace nada.
pub(crate) fn secure_dir(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Restringe un fichero a `0600` (Unix). En Windows no hace nada.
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

/// `$VAR` si existe; si no, `$HOME/<fallback>`.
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
    // Linux/macOS: XDG data dir o ~/.local/share.
    xdg_dir("XDG_DATA_HOME", ".local/share")
        .unwrap_or_else(base_dir)
        .join("QD")
}

/// Junto al EXE si se puede escribir; si no (p. ej. `C:\Program Files`),
/// en `%LOCALAPPDATA%\QD` o `$XDG_DATA_HOME/QD`.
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
        // El directorio de datos guarda tokens, base de datos y perfil web.
        std::fs::create_dir_all(base.join("data")).ok();
        secure_dir(&base.join("data"));
        base
    })
    .clone()
}

/// `true` si los datos viven junto al ejecutable en vez de en XDG.
pub fn is_portable() -> bool {
    portable_base() == base_dir()
}

pub fn app_dir() -> PathBuf {
    portable_base().join("data")
}

/// Caché regenerable (portadas). En modo portable sigue junto a los datos.
pub fn cache_root() -> PathBuf {
    if is_portable() || cfg!(windows) {
        app_dir()
    } else {
        xdg_dir("XDG_CACHE_HOME", ".cache")
            .map(|p| p.join("QD"))
            .unwrap_or_else(app_dir)
    }
}

/// Logs y estado no esencial.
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

/// Carpeta de descargas del usuario (`XDG_DOWNLOAD_DIR` o `~/Downloads`).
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

/// Renombra `datos/`→`data/` y `Descargas/`→`Downloads/` conservando el contenido.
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

/// Número máximo de conexiones inactivas que se conservan para reutilizar.
const MAX_IDLE: usize = 8;

/// Pool mínimo de conexiones SQLite.
///
/// Abrir una conexión por operación repetía el handshake, los PRAGMA y la
/// validación del esquema. Aquí se reciclan entre llamadas (WAL permite
/// lectores concurrentes) y el esquema se migra una sola vez por proceso.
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
        let cx = match lock(&self.idle).pop() {
            Some(cx) => cx,
            None => open_connection(&self.db)?,
        };
        self.migrate(&cx)?;
        Ok(PooledConnection {
            pool: self,
            conn: Some(cx),
        })
    }

    /// Crea/actualiza el esquema una sola vez; el resto de conexiones ya lo ven.
    fn migrate(&self, cx: &Connection) -> rusqlite::Result<()> {
        if self.ready.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = lock(&self.init);
        if !self.ready.load(Ordering::Acquire) {
            init_schema(cx)?;
            self.ready.store(true, Ordering::Release);
        }
        Ok(())
    }
}

/// Conexión prestada por el pool; la devuelve al soltarse.
struct PooledConnection<'a> {
    pool: &'a Pool,
    conn: Option<Connection>,
}

impl std::ops::Deref for PooledConnection<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        // INVARIANTE: `conn` solo se vacía en `Drop`.
        self.conn.as_ref().expect("conexión activa")
    }
}

impl std::ops::DerefMut for PooledConnection<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("conexión activa")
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
    // Mejor esfuerzo: una BD de solo lectura debe seguir siendo legible.
    let _ = cx.busy_timeout(std::time::Duration::from_secs(5));
    let _: rusqlite::Result<String> = cx.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0));
    let _ = cx.pragma_update(None, "synchronous", "NORMAL");
    Ok(cx)
}

fn init_schema(cx: &Connection) -> rusqlite::Result<()> {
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

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool::new(app_dir().join("data.db")))
}

fn conn() -> rusqlite::Result<PooledConnection<'static>> {
    pool().checkout()
}

pub fn get_setting(key: &str) -> String {
    conn()
        .and_then(|cx| {
            cx.query_row("SELECT v FROM settings WHERE k=?", [key], |r| {
                r.get::<_, String>(0)
            })
        })
        .unwrap_or_default()
}

pub fn set_setting(key: &str, value: &str) {
    if let Ok(cx) = conn() {
        cx.execute(
            "INSERT OR REPLACE INTO settings(k,v) VALUES(?,?)",
            params![key, value],
        )
        .ok();
    }
}

#[derive(Clone, Debug, Default)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub package: String,
    pub price: String,
    pub size: String,
    pub publisher: String,
    pub store_url: String,
    pub owned: bool,
    pub verified_at: i64,
    pub art_url: String,
    pub info: Value,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn upsert_game(cx: &Connection, game: &Game) {
    let prev: Option<(i64, i64, String, String)> = cx
        .query_row(
            "SELECT owned, verified_at, art_url, data FROM library WHERE id=?",
            [&game.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();
    let (owned, verified_at, mut art, prev_data) =
        prev.unwrap_or((0, 0, String::new(), String::new()));
    if !game.art_url.is_empty() {
        art = game.art_url.clone();
    }
    let mut platform = game
        .info
        .get("platform")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if platform.is_empty() {
        platform = serde_json::from_str::<Value>(&prev_data)
            .ok()
            .and_then(|v| {
                v.get("platform")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
    }
    let blob = serde_json::to_string(&serde_json::json!({
        "id": game.id, "name": game.name, "package": game.package,
        "price": game.price, "size": game.size, "publisher": game.publisher,
        "store_url": game.store_url,
        "genres": game.info.get("genres").cloned().unwrap_or(Value::Null),
        "image_url": game.info.get("image_url").cloned().unwrap_or(Value::Null),
        "art_url": art, "platform": platform,
    }))
    .unwrap_or_default();
    cx.execute(
        "INSERT OR REPLACE INTO library VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            game.id,
            game.name,
            game.package,
            game.price,
            game.size,
            game.publisher,
            game.store_url,
            now(),
            owned,
            verified_at,
            blob,
            art
        ],
    )
    .ok();
}

pub fn library_add(game: &Game) {
    if let Ok(cx) = conn() {
        upsert_game(&cx, game);
    }
}

/// Alta/actualización en lote con una sola conexión y transacción.
///
/// Cada `conn()` valida el esquema; con cientos de filas, abrir una conexión
/// por juego bloqueaba la UI durante segundos.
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

/// Marca propiedad en lote con una sola conexión y transacción.
pub fn library_set_owned_batch(ids: &[String], owned: bool) {
    if ids.is_empty() {
        return;
    }
    let Ok(mut cx) = conn() else { return };
    let Ok(tx) = cx.transaction() else { return };
    let t = now();
    for id in ids {
        tx.execute(
            "UPDATE library SET owned=?, verified_at=? WHERE id=?",
            params![owned as i64, t, id],
        )
        .ok();
    }
    tx.commit().ok();
}

pub fn library_set_platform(app_id: &str, platform: &str) {
    library_set_info(app_id, "platform", platform);
}

pub fn library_set_info(app_id: &str, key: &str, value: &str) {
    if let Ok(cx) = conn() {
        let data: String = cx
            .query_row("SELECT data FROM library WHERE id=?", [app_id], |r| {
                r.get(0)
            })
            .unwrap_or_default();
        let mut v: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.insert(key.into(), Value::String(value.into()));
            cx.execute(
                "UPDATE library SET data=? WHERE id=?",
                params![v.to_string(), app_id],
            )
            .ok();
        }
    }
}

pub fn library_all() -> Vec<Game> {
    let Ok(cx) = conn() else { return vec![] };
    let mut st = match cx.prepare(
        "SELECT id,name,package,price,size,publisher,store_url,owned,verified_at,data,art_url
         FROM library ORDER BY name",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    st.query_map([], |r| {
        let data: String = r.get(9)?;
        let info: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
        Ok(Game {
            id: r.get(0)?,
            name: r.get(1)?,
            package: r.get(2)?,
            price: r.get(3)?,
            size: r.get(4)?,
            publisher: r.get(5)?,
            store_url: r.get(6)?,
            owned: r.get::<_, i64>(7)? == 1,
            verified_at: r.get(8)?,
            art_url: r.get(10)?,
            info,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_recycles_connections() {
        let dir = std::env::temp_dir().join(format!("qd-pool-{}", std::process::id()));
        let pool = Pool::new(dir.join("pool.db"));

        let cx = pool.checkout().expect("conexión");
        let one: i64 = cx
            .query_row("SELECT 1", [], |r| r.get(0))
            .expect("consulta");
        drop(cx);

        assert_eq!(one, 1);
        assert_eq!(lock(&pool.idle).len(), 1, "la conexión debe volver al pool");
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
            "la fila de prueba debe existir y estar owned"
        );
    }
}
