//! Outil externe : keystats-migrate [chemin\stats.db]
//! Même code que la migration automatique du logiciel.
use std::path::PathBuf;

fn main() {
    let path = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(keystats_db::default_path);
    println!("Base : {}", path.display());
    match keystats_db::open_and_migrate(&path) {
        Ok((_, r)) if r.fresh => println!("Base neuve créée (v{}).", r.to),
        Ok((_, r)) if r.from == r.to => println!("Déjà en v{} : rien à faire.", r.to),
        Ok((_, r)) => println!("Migrée v{} -> v{}. Sauvegarde : {:?}", r.from, r.to, r.backup),
        Err(e) => { eprintln!("ERREUR : {e}\nLa base d'origine n'a pas été modifiée."); std::process::exit(1); }
    }
}
