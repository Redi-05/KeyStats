//! Accès à la base KeyStats : chemins, ouverture, migrations versionnées.
//!
//! v6 (KeyStats 1.1.0) : les touches alphanumériques / de ponctuation sont enregistrées selon le
//! caractère produit par la disposition active du clavier (`keys::CHAR_KEY_BASE + char`) plutôt
//! que par leur scancode physique. La migration depuis v4/v5 demande donc à l'utilisateur le layout
//! sous lequel ses anciennes touches ont été enregistrées.

use keys::{is_layout_scan, MigrationLayout};
use rusqlite::{params, Connection, Transaction};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub mod keys;
pub mod write;

pub const CURRENT: i64 = 6;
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
    #[error("migration requise depuis v{0} vers v{CURRENT} (choix du layout nécessaire)")]
    MigrationRequired(i64),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbStatus {
    /// Aucune base ou fichier vide : prêt à être créé directement en v6.
    Fresh,
    /// Base déjà en v6 (à jour).
    Current,
    /// Base en v4 ou v5 : migration vers v6 requise avec choix du layout d'origine.
    NeedsLayoutMigration { from: i64 },
    /// Version non prise en charge (< 4, > 6, ou schéma inconnu).
    Unsupported(String),
}

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub from: i64,
    pub to: i64,
    pub backup: Option<PathBuf>,
    pub fresh: bool,
}

#[derive(Debug, Default, Clone)]
pub struct MigrationPreview {
    pub from_version: i64,
    pub total_presses: i64,
    /// Top touches dépendantes du layout enregistrées dans l'ancienne base : `(old_scan_id, presses)`.
    pub top_layout_keys: Vec<(i64, i64)>,
    pub old_names: HashMap<i64, String>,
}

pub fn schema_version(c: &Connection) -> Result<Option<i64>> {
    let has_meta: bool = c.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='meta'",
        [],
        |r| r.get::<_, i64>(0),
    )? > 0;
    if !has_meta {
        return Ok(None);
    }
    let v: Option<String> = c.query_row("SELECT v FROM meta WHERE k='schema'", [], |r| r.get(0)).ok();
    Ok(v.and_then(|s| s.parse().ok()))
}

fn check_status(c: &Connection) -> Result<DbStatus> {
    match schema_version(c)? {
        None => {
            let has_old: bool = c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='key_min'",
                [],
                |r| r.get::<_, i64>(0),
            )? > 0;
            if has_old {
                Ok(DbStatus::Unsupported("base inconnue (key_min sans meta.schema)".into()))
            } else {
                Ok(DbStatus::Fresh)
            }
        }
        Some(v) if v == CURRENT => Ok(DbStatus::Current),
        Some(v) if v > CURRENT => Ok(DbStatus::Unsupported(format!(
            "base en v{v}, ce logiciel gère jusqu'à v{CURRENT} : mets-le à jour"
        ))),
        Some(v) if v < 4 => Ok(DbStatus::Unsupported(format!(
            "base en v{v} : ouvre-la d'abord avec l'ancien KeyStats (v4)"
        ))),
        Some(v) => Ok(DbStatus::NeedsLayoutMigration { from: v }),
    }
}

/// Inspecte la base en lecture seule sans la créer ni la modifier.
pub fn inspect(path: &Path) -> Result<DbStatus> {
    if !path.exists() {
        return Ok(DbStatus::Fresh);
    }
    let meta = std::fs::metadata(path)?;
    if meta.len() == 0 {
        return Ok(DbStatus::Fresh);
    }
    let c = open_readonly(path)?;
    check_status(&c)
}

/// Lit un aperçu en lecture seule des touches enregistrées dans une ancienne base (v4 ou v5)
/// pour aider l'utilisateur à choisir le bon layout avant la migration.
pub fn preview_old_keys(path: &Path) -> Result<MigrationPreview> {
    let c = open_readonly(path)?;
    let from_version = match check_status(&c)? {
        DbStatus::NeedsLayoutMigration { from } => from,
        DbStatus::Current => CURRENT,
        DbStatus::Fresh => return Ok(MigrationPreview::default()),
        DbStatus::Unsupported(msg) => return Err(Error::Msg(msg)),
    };
    let table = if from_version >= 5 { "key_b" } else { "key_min" };
    let total_presses: i64 = c
        .query_row(&format!("SELECT COALESCE(SUM(n),0) FROM {table}"), [], |r| r.get(0))
        .unwrap_or(0);
    let mut top_layout_keys = Vec::new();
    {
        let mut st = c.prepare(&format!("SELECT key, SUM(n) AS s FROM {table} GROUP BY key ORDER BY s DESC"))?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for (k, n) in rows.flatten() {
            if n > 0 && is_layout_scan(k) {
                top_layout_keys.push((k, n));
            }
        }
    }
    let mut old_names = HashMap::new();
    if let Ok(mut st) = c.prepare("SELECT id, name FROM keys") {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))) {
            for (id, name) in rows.flatten() {
                old_names.insert(id, name);
            }
        }
    }
    Ok(MigrationPreview {
        from_version,
        total_presses,
        top_layout_keys,
        old_names,
    })
}

fn init_fresh(c: &mut Connection) -> Result<()> {
    let tx = c.transaction()?;
    tx.execute_batch(include_str!("migrations/base.sql"))?;
    tx.execute_batch(include_str!("migrations/v5_tables.sql"))?;
    tx.execute("INSERT OR REPLACE INTO meta VALUES('schema',?)", [CURRENT.to_string()])?;
    tx.execute("INSERT OR IGNORE INTO meta VALUES('grid','128x72')", [])?;
    tx.commit()?;
    Ok(())
}

/// Ouvre la base si elle est déjà en v6 ou la crée si elle est neuve.
/// Refuse d'ouvrir une ancienne base (v4/v5) tant que l'utilisateur n'a pas choisi son layout de migration.
pub fn open_or_create(path: &Path) -> Result<(Connection, Report)> {
    let mut c = open(path)?;
    let mut rep = Report::default();
    match check_status(&c)? {
        DbStatus::Fresh => {
            init_fresh(&mut c)?;
            rep.fresh = true;
            rep.to = CURRENT;
        }
        DbStatus::Current => {
            rep.from = CURRENT;
            rep.to = CURRENT;
        }
        DbStatus::NeedsLayoutMigration { from } => {
            return Err(Error::MigrationRequired(from));
        }
        DbStatus::Unsupported(msg) => {
            return Err(Error::Msg(msg));
        }
    }
    Ok((c, rep))
}

/// Ouvre la base, la crée si elle est neuve, ou la migre jusqu'en v6 en appliquant `layout`
/// aux anciennes touches enregistrées par scancode physique.
/// Avant toute conversion : sauvegarde complète `.avant-v<N>-<epoch>.bak`.
pub fn open_and_migrate_with_layout(path: &Path, layout: &MigrationLayout) -> Result<(Connection, Report)> {
    let mut c = open(path)?;
    let mut rep = Report::default();
    match check_status(&c)? {
        DbStatus::Fresh => {
            init_fresh(&mut c)?;
            rep.fresh = true;
            rep.to = CURRENT;
        }
        DbStatus::Current => {
            rep.from = CURRENT;
            rep.to = CURRENT;
        }
        DbStatus::Unsupported(msg) => {
            return Err(Error::Msg(msg));
        }
        DbStatus::NeedsLayoutMigration { from } => {
            c.pragma_update(None, "wal_checkpoint", "TRUNCATE").ok();
            let bak = path.with_extension(format!("db.avant-v{}-{}.bak", CURRENT, now_secs()));
            std::fs::copy(path, &bak)?;
            rep.from = from;
            rep.backup = Some(bak);

            if from < 5 {
                let tx = c.transaction()?;
                tx.execute_batch(include_str!("migrations/base.sql"))?;
                v5(&tx)?;
                tx.execute("INSERT OR REPLACE INTO meta VALUES('schema','5')", [])?;
                tx.commit()?;
            }
            if from < 6 {
                let tx = c.transaction()?;
                tx.execute_batch(include_str!("migrations/base.sql"))?;
                v6(&tx, layout)?;
                tx.execute("INSERT OR REPLACE INTO meta VALUES('schema','6')", [])?;
                tx.commit()?;
            }
            rep.to = CURRENT;
            c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;
        }
    }
    Ok((c, rep))
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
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
        if a != b {
            return Err(Error::Msg(format!("migration v5 : {name} {a} != {b}")));
        }
    }
    tx.execute("INSERT OR REPLACE INTO meta VALUES('grid','128x72')", [])?;
    tx.execute("INSERT OR REPLACE INTO meta VALUES('migrated_v5_at',?)", [now_secs().to_string()])?;
    Ok(())
}

/// v5 (scancodes physiques) -> v6 (identifiants basés sur le caractère selon le layout choisi).
fn v6(tx: &Transaction, layout: &MigrationLayout) -> Result<()> {
    let k_n0 = sum(tx, "SELECT SUM(n) FROM key_b")?;
    let k_pn0 = sum(tx, "SELECT SUM(p_n) FROM key_b")?;
    let k_psum0 = sum(tx, "SELECT SUM(p_sum) FROM key_b")?;
    let k_gn0 = sum(tx, "SELECT SUM(g_n) FROM key_b")?;
    let k_gsum0 = sum(tx, "SELECT SUM(g_sum) FROM key_b")?;
    let cb0 = sum(tx, "SELECT SUM(n) FROM combo_b")?;

    tx.execute_batch("DROP TABLE IF EXISTS temp._kmap; CREATE TEMP TABLE _kmap(old_id INTEGER PRIMARY KEY, new_id INTEGER NOT NULL, name TEXT NOT NULL);")?;
    {
        let mut ins = tx.prepare("INSERT OR REPLACE INTO temp._kmap(old_id, new_id, name) VALUES(?,?,?)")?;
        for (old_id, new_id, name) in &layout.map {
            ins.execute(params![old_id, new_id, name])?;
        }
    }

    // Lecture des anciens noms de touches avant réécriture de `keys`, pour corriger `combo_b` si besoin.
    let mut old_keys: Vec<(i64, String)> = Vec::new();
    {
        let mut st = tx.prepare("SELECT id, COALESCE(name, '') FROM keys")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows.flatten() {
            old_keys.push(row);
        }
    }

    // 1) Réécriture de `key_b` (regroupement par (t, app, new_key) pour fusionner d'éventuels doublons)
    tx.execute_batch(
        "CREATE TABLE key_b_new(
           t INTEGER NOT NULL, app INTEGER NOT NULL, key INTEGER NOT NULL,
           n INTEGER NOT NULL,
           p_n INTEGER NOT NULL DEFAULT 0, p_sum INTEGER NOT NULL DEFAULT 0, p_min INTEGER, p_max INTEGER,
           g_n INTEGER NOT NULL DEFAULT 0, g_sum INTEGER NOT NULL DEFAULT 0, g_min INTEGER,
           PRIMARY KEY(t,app,key)) WITHOUT ROWID;
         INSERT INTO key_b_new(t,app,key,n,p_n,p_sum,p_min,p_max,g_n,g_sum,g_min)
           SELECT k.t, k.app, COALESCE(m.new_id, k.key) AS nk,
                  SUM(k.n), SUM(k.p_n), SUM(k.p_sum), MIN(k.p_min), MAX(k.p_max),
                  SUM(k.g_n), SUM(k.g_sum), MIN(k.g_min)
           FROM key_b k
           LEFT JOIN temp._kmap m ON m.old_id = k.key
           GROUP BY k.t, k.app, nk;
         DROP TABLE key_b;
         ALTER TABLE key_b_new RENAME TO key_b;",
    )?;

    // 2) Réécriture sécurisée de `combo_b` si les anciens noms de `keys` ne correspondaient pas au layout choisi.
    let map_by_old: HashMap<i64, &str> = layout.map.iter().map(|(o, _, nm)| (*o, nm.as_str())).collect();
    let mut name_counts: HashMap<&str, usize> = HashMap::new();
    for (_, nm) in &old_keys {
        if !nm.is_empty() {
            *name_counts.entry(nm.as_str()).or_default() += 1;
        }
    }
    let mut name_remap: HashMap<String, String> = HashMap::new();
    for (id, old_nm) in &old_keys {
        if old_nm.is_empty() || name_counts.get(old_nm.as_str()).copied().unwrap_or(0) != 1 {
            continue;
        }
        if let Some(&new_nm) = map_by_old.get(id) {
            if old_nm != new_nm {
                name_remap.insert(old_nm.clone(), new_nm.to_string());
            }
        }
    }
    if !name_remap.is_empty() {
        let mut distinct_combos: Vec<String> = Vec::new();
        {
            let mut st = tx.prepare("SELECT DISTINCT combo FROM combo_b")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            for c in rows.flatten() {
                distinct_combos.push(c);
            }
        }
        let mut changed_combos: Vec<(String, String)> = Vec::new();
        for c in distinct_combos {
            if let Some((prefix, suffix)) = c.rsplit_once('+') {
                if let Some(new_suffix) = name_remap.get(suffix) {
                    changed_combos.push((c.clone(), format!("{prefix}+{new_suffix}")));
                }
            }
        }
        if !changed_combos.is_empty() {
            tx.execute_batch("DROP TABLE IF EXISTS temp._cmap; CREATE TEMP TABLE _cmap(old_c TEXT PRIMARY KEY, new_c TEXT NOT NULL);")?;
            {
                let mut ins = tx.prepare("INSERT OR REPLACE INTO temp._cmap(old_c, new_c) VALUES(?,?)")?;
                for (o, n) in &changed_combos {
                    ins.execute(params![o, n])?;
                }
            }
            tx.execute_batch(
                "CREATE TABLE combo_b_new(t INTEGER NOT NULL, app INTEGER NOT NULL, combo TEXT NOT NULL, n INTEGER NOT NULL,
                   PRIMARY KEY(t,app,combo)) WITHOUT ROWID;
                 INSERT INTO combo_b_new(t,app,combo,n)
                   SELECT c.t, c.app, COALESCE(m.new_c, c.combo) AS nc, SUM(c.n)
                   FROM combo_b c
                   LEFT JOIN temp._cmap m ON m.old_c = c.combo
                   GROUP BY c.t, c.app, nc;
                 DROP TABLE combo_b;
                 ALTER TABLE combo_b_new RENAME TO combo_b;
                 DROP TABLE temp._cmap;",
            )?;
        }
    }

    // 3) Réécriture de la table `keys` : on conserve les touches fixes et on remplace les scancodes convertis.
    tx.execute_batch(
        "CREATE TABLE keys_new(id INTEGER PRIMARY KEY, name TEXT, vk INTEGER, scan INTEGER, ext INTEGER);
         INSERT OR IGNORE INTO keys_new(id, name, vk, scan, ext)
           SELECT id, name, vk, scan, ext FROM keys WHERE id NOT IN (SELECT old_id FROM temp._kmap);
         INSERT OR REPLACE INTO keys_new(id, name, vk, scan, ext)
           SELECT m.new_id, m.name, COALESCE(k.vk, 0), COALESCE(k.scan, m.old_id), COALESCE(k.ext, 0)
           FROM temp._kmap m
           LEFT JOIN keys k ON k.id = m.old_id
           WHERE k.id IS NOT NULL OR EXISTS (SELECT 1 FROM key_b WHERE key = m.new_id);
         DROP TABLE keys;
         ALTER TABLE keys_new RENAME TO keys;
         DROP TABLE temp._kmap;",
    )?;

    // 4) Vérifications d'intégrité strictes (rollback automatique en cas de moindre écart).
    let checks = [
        ("touches (n)", k_n0, sum(tx, "SELECT SUM(n) FROM key_b")?),
        ("durées (p_n)", k_pn0, sum(tx, "SELECT SUM(p_n) FROM key_b")?),
        ("durées (p_sum)", k_psum0, sum(tx, "SELECT SUM(p_sum) FROM key_b")?),
        ("intervalles (g_n)", k_gn0, sum(tx, "SELECT SUM(g_n) FROM key_b")?),
        ("intervalles (g_sum)", k_gsum0, sum(tx, "SELECT SUM(g_sum) FROM key_b")?),
        ("raccourcis", cb0, sum(tx, "SELECT SUM(n) FROM combo_b")?),
    ];
    for (name, a, b) in checks {
        if a != b {
            return Err(Error::Msg(format!("migration v6 : {name} {a} != {b}")));
        }
    }

    tx.execute("INSERT OR REPLACE INTO meta VALUES('migrated_v6_at',?)", [now_secs().to_string()])?;
    tx.execute("INSERT OR REPLACE INTO meta VALUES('migrated_v6_layout',?)", [&layout.code])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{char_key_id, Layout};

    fn tmp_db(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("keystats-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("stats.db")
    }

    #[test]
    fn fresh_db_starts_at_v6() {
        let path = tmp_db("fresh");
        assert_eq!(inspect(&path).unwrap(), DbStatus::Fresh);
        let (conn, rep) = open_or_create(&path).unwrap();
        assert!(rep.fresh);
        assert_eq!(rep.to, 6);
        assert_eq!(schema_version(&conn).unwrap(), Some(6));
        drop(conn);
        assert_eq!(inspect(&path).unwrap(), DbStatus::Current);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn v5_requires_migration_and_migrates_with_azerty() {
        let path = tmp_db("v5_azerty");
        {
            let c = open(&path).unwrap();
            c.execute_batch(include_str!("migrations/base.sql")).unwrap();
            c.execute_batch(include_str!("migrations/v5_tables.sql")).unwrap();
            c.execute("INSERT INTO meta VALUES('schema','5')", []).unwrap();
            c.execute("INSERT INTO keys VALUES(0x10,'Q',0x51,0x10,0)", []).unwrap();
            c.execute("INSERT INTO keys VALUES(0x1E,'A',0x41,0x1E,0)", []).unwrap();
            c.execute("INSERT INTO keys VALUES(0x03,'2',0x32,0x03,0)", []).unwrap();
            c.execute("INSERT INTO keys VALUES(0x39,'SPACE',0x20,0x39,0)", []).unwrap();
            // 0x10 (= A en AZERTY), 0x1E (= Q en AZERTY), 0x03 (= é en AZERTY), 0x39 (= Espace fixe)
            c.execute("INSERT INTO key_b VALUES(100,0,0x10, 50, 40, 4000, 50, 200, 30, 9000, 100)", []).unwrap();
            c.execute("INSERT INTO key_b VALUES(100,0,0x1E, 10, 10, 1000, 60, 150,  5, 2000, 200)", []).unwrap();
            c.execute("INSERT INTO key_b VALUES(100,0,0x03, 25, 20, 1800, 40, 180, 12, 3600, 120)", []).unwrap();
            c.execute("INSERT INTO key_b VALUES(100,0,0x39, 80, 80, 7200, 30, 250, 70, 8000,  80)", []).unwrap();
            // Combos enregistrés avec les anciens noms US alors que l'utilisateur tapait en AZERTY
            c.execute("INSERT INTO combo_b VALUES(100,0,'Ctrl+Q', 12)", []).unwrap(); // venait de 0x10 -> Ctrl+A
            c.execute("INSERT INTO combo_b VALUES(100,0,'Ctrl+A',  3)", []).unwrap(); // venait de 0x1E -> Ctrl+Q
            c.execute("INSERT INTO combo_b VALUES(100,0,'Ctrl+SPACE', 4)", []).unwrap();
        }

        assert_eq!(inspect(&path).unwrap(), DbStatus::NeedsLayoutMigration { from: 5 });
        assert!(matches!(open_or_create(&path), Err(Error::MigrationRequired(5))));

        let prev = preview_old_keys(&path).unwrap();
        assert_eq!(prev.from_version, 5);
        assert_eq!(prev.total_presses, 165);
        assert_eq!(prev.top_layout_keys, vec![(0x10, 50), (0x03, 25), (0x1E, 10)]);

        let layout = MigrationLayout::from_preset(Layout::AzertyFr);
        let (conn, rep) = open_and_migrate_with_layout(&path, &layout).unwrap();
        assert_eq!(rep.from, 5);
        assert_eq!(rep.to, 6);
        assert!(rep.backup.as_ref().unwrap().exists());

        let count = |k: i64| -> i64 {
            conn.query_row("SELECT COALESCE(SUM(n),0) FROM key_b WHERE key=?", [k], |r| r.get(0)).unwrap()
        };
        assert_eq!(count(char_key_id('a')), 50);
        assert_eq!(count(char_key_id('q')), 10);
        assert_eq!(count(char_key_id('é')), 25);
        assert_eq!(count(0x39), 80); // Espace inchangé
        assert_eq!(count(0x10), 0);
        assert_eq!(count(0x1E), 0);

        let name = |k: i64| -> String {
            conn.query_row("SELECT name FROM keys WHERE id=?", [k], |r| r.get(0)).unwrap()
        };
        assert_eq!(name(char_key_id('a')), "A");
        assert_eq!(name(char_key_id('q')), "Q");
        assert_eq!(name(char_key_id('é')), "é");

        let combo = |c: &str| -> i64 {
            conn.query_row("SELECT COALESCE(SUM(n),0) FROM combo_b WHERE combo=?", [c], |r| r.get(0)).unwrap()
        };
        assert_eq!(combo("Ctrl+A"), 12);
        assert_eq!(combo("Ctrl+Q"), 3);
        assert_eq!(combo("Ctrl+SPACE"), 4);

        let mig_layout: String = conn.query_row("SELECT v FROM meta WHERE k='migrated_v6_layout'", [], |r| r.get(0)).unwrap();
        assert_eq!(mig_layout, "azerty-fr");

        drop(conn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn v5_merges_duplicate_targets_under_qwerty_us() {
        let path = tmp_db("v5_merge");
        {
            let c = open(&path).unwrap();
            c.execute_batch(include_str!("migrations/base.sql")).unwrap();
            c.execute_batch(include_str!("migrations/v5_tables.sql")).unwrap();
            c.execute("INSERT INTO meta VALUES('schema','5')", []).unwrap();
            // 0x2B et 0x56 produisent tous les deux '\' en QWERTY US : leurs stats doivent fusionner proprement.
            c.execute("INSERT INTO key_b VALUES(200,0,0x2B, 10, 10, 1000, 40, 200, 5, 500, 80)", []).unwrap();
            c.execute("INSERT INTO key_b VALUES(200,0,0x56,  7,  5,  600, 20, 300, 4, 400, 50)", []).unwrap();
        }
        let layout = MigrationLayout::from_preset(Layout::QwertyUs);
        let (conn, _) = open_and_migrate_with_layout(&path, &layout).unwrap();
        let row: (i64, i64, i64, i64, i64, i64, i64, i64) = conn.query_row(
            "SELECT n, p_n, p_sum, p_min, p_max, g_n, g_sum, g_min FROM key_b WHERE key=?",
            [char_key_id('\\')],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        ).unwrap();
        assert_eq!(row, (17, 15, 1600, 20, 300, 9, 900, 50));
        drop(conn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn v4_migrates_through_v5_to_v6() {
        let path = tmp_db("v4_to_v6");
        {
            let c = open(&path).unwrap();
            c.execute_batch(include_str!("migrations/base.sql")).unwrap();
            c.execute_batch(
                "CREATE TABLE key_min(t INTEGER, app INTEGER, key INTEGER, n INTEGER);
                 CREATE TABLE combo_min(t INTEGER, app INTEGER, combo TEXT, n INTEGER);
                 CREATE TABLE mouse_min(t INTEGER, app INTEGER, btn TEXT, n INTEGER);
                 CREATE TABLE cell_min(t INTEGER, app INTEGER, btn TEXT, cell INTEGER, n INTEGER);
                 INSERT INTO meta VALUES('schema','4');
                 INSERT INTO key_min VALUES(10, 0, 0x1E, 42);
                 INSERT INTO mouse_min VALUES(10, 0, 'L', 5);
                 INSERT INTO cell_min VALUES(10, 0, 'L', 100, 5);
                 INSERT INTO combo_min VALUES(10, 0, 'Ctrl+A', 2);",
            ).unwrap();
        }
        assert_eq!(inspect(&path).unwrap(), DbStatus::NeedsLayoutMigration { from: 4 });
        let layout = MigrationLayout::from_preset(Layout::QwertyUs);
        let (conn, rep) = open_and_migrate_with_layout(&path, &layout).unwrap();
        assert_eq!(rep.from, 4);
        assert_eq!(rep.to, 6);
        let n: i64 = conn.query_row("SELECT n FROM key_b WHERE key=?", [char_key_id('a')], |r| r.get(0)).unwrap();
        assert_eq!(n, 42);
        drop(conn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
