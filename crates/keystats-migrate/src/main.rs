//! Outil externe : keystats-migrate [--layout <layout>] [chemin\stats.db]
//! Même code que la migration du logiciel. Pour passer de v4/v5 à v6, demande sous quelle
//! disposition de clavier les anciennes touches ont été enregistrées.
use keystats_db::keys::{Layout, MigrationLayout};
use keystats_db::DbStatus;
use std::io::{self, Write};
use std::path::PathBuf;

fn usage() {
    eprintln!("Usage : keystats-migrate [--layout <azerty-fr|azerty-be|qwerty-us|qwerty-iso|qwertz-de>] [chemin\\stats.db]");
}

fn prompt_layout(path: &PathBuf, from: i64) -> Layout {
    println!("\nBase en v{from} -> v{} : les touches sont désormais enregistrées selon la disposition du clavier.", keystats_db::CURRENT);
    if let Ok(prev) = keystats_db::preview_old_keys(path) {
        if !prev.top_layout_keys.is_empty() {
            println!("Aperçu de vos 5 touches alphanumériques les plus enregistrées selon chaque disposition :");
            for (i, &l) in Layout::ALL.iter().enumerate() {
                let top: Vec<String> = prev
                    .top_layout_keys
                    .iter()
                    .take(5)
                    .map(|&(sc, n)| format!("{} ({n})", l.label_for_scan(sc).unwrap_or_else(|| format!("#{sc:X}"))))
                    .collect();
                println!("  {}. {:<14} -> {}", i + 1, l.name(), top.join(", "));
            }
        } else {
            for (i, &l) in Layout::ALL.iter().enumerate() {
                println!("  {}. {}", i + 1, l.name());
            }
        }
    } else {
        for (i, &l) in Layout::ALL.iter().enumerate() {
            println!("  {}. {}", i + 1, l.name());
        }
    }

    loop {
        print!("Choisissez la disposition d'origine [1-{}] : ", Layout::ALL.len());
        let _ = io::stdout().flush();
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_err() {
            eprintln!("Entrée interrompue. Aucune modification effectuée.");
            std::process::exit(1);
        }
        let s = line.trim();
        if let Ok(idx) = s.parse::<usize>() {
            if (1..=Layout::ALL.len()).contains(&idx) {
                return Layout::ALL[idx - 1];
            }
        }
        if let Some(l) = Layout::from_code(s) {
            return l;
        }
        println!("Choix invalide. Entrez un numéro entre 1 et {} (ou ex. azerty-fr, qwerty-us).", Layout::ALL.len());
    }
}

fn main() {
    let mut path: Option<PathBuf> = None;
    let mut layout_arg: Option<Layout> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                usage();
                return;
            }
            "--layout" | "-l" => {
                let Some(val) = args.next() else {
                    eprintln!("ERREUR : --layout attend une valeur.");
                    usage();
                    std::process::exit(1);
                };
                match Layout::from_code(&val) {
                    Some(l) => layout_arg = Some(l),
                    None => {
                        eprintln!("ERREUR : layout inconnu '{val}'.");
                        usage();
                        std::process::exit(1);
                    }
                }
            }
            _ => path = Some(PathBuf::from(a)),
        }
    }
    let path = path.unwrap_or_else(keystats_db::default_path);
    println!("Base : {}", path.display());

    let status = match keystats_db::inspect(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ERREUR : {e}");
            std::process::exit(1);
        }
    };

    match status {
        DbStatus::Current => {
            println!("Déjà en v{} : rien à faire.", keystats_db::CURRENT);
        }
        DbStatus::Fresh => match keystats_db::open_or_create(&path) {
            Ok((_, r)) => println!("Base neuve créée (v{}).", r.to),
            Err(e) => {
                eprintln!("ERREUR : {e}");
                std::process::exit(1);
            }
        },
        DbStatus::Unsupported(msg) => {
            eprintln!("ERREUR : {msg}\nLa base d'origine n'a pas été modifiée.");
            std::process::exit(1);
        }
        DbStatus::NeedsLayoutMigration { from } => {
            let layout = layout_arg.unwrap_or_else(|| prompt_layout(&path, from));
            println!("Migration avec la disposition : {}…", layout.name());
            let ml = MigrationLayout::from_preset(layout);
            match keystats_db::open_and_migrate_with_layout(&path, &ml) {
                Ok((_, r)) => println!("Migrée v{} -> v{}. Sauvegarde : {:?}", r.from, r.to, r.backup),
                Err(e) => {
                    eprintln!("ERREUR : {e}\nLa base d'origine n'a pas été modifiée.");
                    std::process::exit(1);
                }
            }
        }
    }
}
