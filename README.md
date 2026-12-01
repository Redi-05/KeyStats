# KeyStats v2 (Rust) — premier jet : collecteur + base + migration

Build (Windows, Rust stable) :  `cargo build --release`
Produit : `keystats-core.exe` (collecteur + icône), `keystats-migrate.exe` (outil externe).
Le panneau `keystats-ui.exe` (étape suivante) se place à côté de keystats-core.exe.

Migration : automatique au démarrage de keystats-core (sauvegarde .bak, transaction, vérification des totaux),
ou manuelle : `keystats-migrate [chemin\stats.db]`.

Extensions prévues :
- nouvelle migration  -> `MIGRATIONS` dans keystats-db/src/lib.rs
- nouvelle table de compteurs -> même moule que key_b (t = bucket 10 s, upsert additif), ignorée par les anciens lecteurs
- nouvelle source d'événements -> nouvelle variante de `Raw` (hooks.rs) + branche dans worker.rs
