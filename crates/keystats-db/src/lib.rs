//! Accès à la base KeyStats : chemins, ouverture, migrations versionnées.
//!
//! AJOUTER UNE MIGRATION PLUS TARD : écrire `fn vN(tx)`, l'ajouter à `MIGRATIONS`,
//! et augmenter `CURRENT`. Rien d'autre à toucher.

use rusqlite::{Connection, Transaction};
use std::path::{Path, PathBuf};

pub mod write;

pub const CURRENT: i64 = 5;
/// Taille d'un bucket de temps en secondes (colonne `t` des tables *_b).
pub const BUCKET_SECS: i64 = 10;
/// Grille de clics actuelle (res = 1). L'ancienne (res = 0) était 64x36.
pub const GRID_W: i64 = 128;
pub const GRID_H: i64 = 72;

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Msg(String),
}
pub type Result<T> = std::result::Result<T, Error>;

pub fn default_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("KeyStats").join("stats.db")
}

pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.pragma_update(None, "journal_mode", "WAL")?;
    c.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(c)
}

pub fn open_readonly(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.pragma_update(None, "query_only", 1)?;
    Ok(c)
}

type MigFn = fn(&Transaction) -> Result<()>;
/// (version cible, fonction). Ordre croissant obligatoire.
const MIGRATIONS: &[(i64, MigFn)] = &[(5, v5)];

#[derive(Debug, Default)]
pub struct Report {
    pub from: i64,
    pub to: i64,
    pub backup: Option<PathBuf>,
    pub fresh: bool,
}

pub fn schema_version(c: &Connection) -> Result<Option<i64>> {
    let has_meta: bool = c.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='meta'", [], |r| r.get::<_, i64>(0))? > 0;
    if !has_meta { return Ok(None); }
    let v: Option<String> = c.query_row("SELECT v FROM meta WHERE k='schema'", [], |r| r.get(0)).ok();
    Ok(v.and_then(|s| s.parse().ok()))
}

/// Ouvre la base, la crée ou la migre si nécessaire. Sûr à appeler à chaque démarrage.
/// Avant toute conversion : sauvegarde complète `.avant-v<N>-<epoch>.bak`.
pub fn open_and_migrate(path: &Path) -> Result<(Connection, Report)> {
    let mut c = open(path)?;
    let cur = schema_version(&c)?;
    let mut rep = Report::default();
    match cur {
        None => {
            // base neuve (ou ancienne base sans meta : on refuse plus bas si elle contient des données)
            let has_old: bool = c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='key_min'", [], |r| r.get::<_, i64>(0))? > 0;
            if has_old { return Err(Error::Msg("base inconnue (key_min sans meta.schema)".into())); }
            let tx = c.transaction()?;
            tx.execute_batch(include_str!("migrations/base.sql"))?;
            tx.execute_batch(include_str!("migrations/v5_tables.sql"))?;
            tx.execute("INSERT OR REPLACE INTO meta VALUES('schema',?)", [CURRENT.to_string()])?;
            tx.execute("INSERT OR IGNORE INTO meta VALUES('grid','128x72')", [])?;
            tx.commit()?;
            rep.fresh = true; rep.to = CURRENT;
        }
        Some(v) if v > CURRENT => {
            return Err(Error::Msg(format!("base en v{v}, ce logiciel gère jusqu'à v{CURRENT} : mets-le à jour")));
        }
        Some(v) if v < 4 => {
            return Err(Error::Msg(format!("base en v{v} : ouvre-la d'abord avec l'ancien KeyStats (v4)")));
        }
        Some(v) if v < CURRENT => {
            c.pragma_update(None, "wal_checkpoint", "TRUNCATE").ok();
            let bak = path.with_extension(format!("db.avant-v{}-{}.bak", CURRENT, now_secs()));
            std::fs::copy(path, &bak)?;
            rep.from = v; rep.backup = Some(bak);
            for (to, f) in MIGRATIONS.iter().filter(|(to, _)| *to > v) {
                let tx = c.transaction()?;
                tx.execute_batch(include_str!("migrations/base.sql"))?;
                f(&tx)?; // erreur => rollback automatique, base intacte
                tx.execute("INSERT OR REPLACE INTO meta VALUES('schema',?)", [to.to_string()])?;
                tx.commit()?;
            }
            rep.to = CURRENT;
            c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;
        }
        Some(v) => { rep.from = v; rep.to = v; }
    }
    Ok((c, rep))
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn sum(tx: &Transaction, sql: &str) -> Result<i64> {
    Ok(tx.query_row(sql, [], |r| r.get::<_, Option<i64>>(0))?.unwrap_or(0))
}

/// v4 (compteurs par minute) -> v5 (buckets de 10 s + stats de durée + grille 128x72 + tl_*).
fn v5(tx: &Transaction) -> Result<()> {
    let k0 = sum(tx, "SELECT SUM(n) FROM key_min")?;
    let m0 = sum(tx, "SELECT SUM(n) FROM mouse_min")?;
    let c0 = sum(tx, "SELECT SUM(n) FROM cell_min")?;
    let cb0 = sum(tx, "SELECT SUM(n) FROM combo_min")?;
    tx.execute_batch(include_str!("migrations/v5_tables.sql"))?;
    tx.execute_batch(include_str!("migrations/v4_to_v5.sql"))?;
    let checks = [
        ("touches", k0, sum(tx, "SELECT SUM(n) FROM key_b")?),
        ("souris", m0, sum(tx, "SELECT SUM(n) FROM mouse_b")?),
        ("cellules", c0, sum(tx, "SELECT SUM(n) FROM click_b")?),
        ("raccourcis", cb0, sum(tx, "SELECT SUM(n) FROM combo_b")?),
        ("frise (touches)", k0, sum(tx, "SELECT SUM(keys) FROM tl_hour")?),
    ];
    for (name, a, b) in checks {
        if a != b { return Err(Error::Msg(format!("migration v5 : {name} {a} != {b}"))); }
    }
    tx.execute("INSERT OR REPLACE INTO meta VALUES('grid','128x72')", [])?;
    tx.execute("INSERT OR REPLACE INTO meta VALUES('migrated_v5_at',?)", [now_secs().to_string()])?;
    Ok(())
}
