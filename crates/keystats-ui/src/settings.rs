//! Réglages de l'interface : petit fichier `clé=valeur` à côté de la base (ui-settings.ini).
//! Il survit aux mises à jour du logiciel ; les clés inconnues sont ignorées, les manquantes gardent leur défaut.
use std::collections::HashMap;
use std::path::Path;

pub fn load(path: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(path)
        .map(|s| s.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect())
        .unwrap_or_default()
}

pub fn render(lines: &[(String, String)]) -> String {
    let mut s = String::from("# KeyStats : réglages de l'interface (modifiable à la main, fermer le panneau avant)\n");
    for (k, v) in lines { s.push_str(&format!("{k}={v}\n")); }
    s
}

pub fn save(path: &Path, text: &str) { let _ = std::fs::write(path, text); }
