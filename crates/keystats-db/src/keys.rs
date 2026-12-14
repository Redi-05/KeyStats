//! Modèle de touches (v6) et dispositions de clavier partagées.
//!
//! Deux familles d'identifiants dans `key_b` / `keys` :
//! - Touches fixes (modificateurs, pavé numérique, navigation, F1-F24, multimédia…) :
//!   identifiants historiques `0x000..=0x2FF` (scancode physique ou `0x200 + vk`).
//! - Touches dépendantes du layout (lettres, chiffres de la rangée supérieure, ponctuation, touches mortes) :
//!   `CHAR_KEY_BASE + canonical_char(c) as i64`, indépendant de la position physique.

/// Décalage des identifiants de touches basées sur le caractère (v6).
pub const CHAR_KEY_BASE: i64 = 0x10000;

/// Les 48 scancodes physiques du bloc principal dont le caractère dépend du layout.
pub const LAYOUT_SCANS: [i64; 48] = [
    0x029, 0x002, 0x003, 0x004, 0x005, 0x006, 0x007, 0x008, 0x009, 0x00A, 0x00B, 0x00C, 0x00D,
    0x010, 0x011, 0x012, 0x013, 0x014, 0x015, 0x016, 0x017, 0x018, 0x019, 0x01A, 0x01B, 0x02B,
    0x01E, 0x01F, 0x020, 0x021, 0x022, 0x023, 0x024, 0x025, 0x026, 0x027, 0x028,
    0x056, 0x02C, 0x02D, 0x02E, 0x02F, 0x030, 0x031, 0x032, 0x033, 0x034, 0x035,
];

/// Forme canonique d'un caractère : minuscule si sa conversion en minuscule est un seul caractère.
/// Garantit `'A'/'a' -> 'a'`, `'Ü'/'ü' -> 'ü'`, `'É'/'é' -> 'é'`, `'ß' -> 'ß'`.
pub fn canonical_char(c: char) -> char {
    let mut low = c.to_lowercase();
    match (low.next(), low.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

/// Identifiant v6 d'une touche de caractère.
pub fn char_key_id(c: char) -> i64 {
    CHAR_KEY_BASE + canonical_char(c) as i64
}

/// Extrait le caractère canonique si `id` représente une touche dépendante du layout.
pub fn char_from_key_id(id: i64) -> Option<char> {
    if id >= CHAR_KEY_BASE {
        let cp = id - CHAR_KEY_BASE;
        u32::try_from(cp).ok().and_then(char::from_u32)
    } else {
        None
    }
}

/// Indique si `id` est une touche de caractère (v6).
pub fn is_char_key(id: i64) -> bool {
    char_from_key_id(id).is_some()
}

/// Libellé d'affichage d'une touche de caractère (identique aux gravures de touches usuelles).
pub fn char_label(c: char) -> String {
    let c = canonical_char(c);
    if c.is_ascii_lowercase() {
        c.to_ascii_uppercase().to_string()
    } else {
        match c {
            'ä' => "Ä".into(),
            'ö' => "Ö".into(),
            'ü' => "Ü".into(),
            _ => c.to_string(),
        }
    }
}

/// Indique si un scancode physique fait partie des 48 touches dépendantes du layout.
pub fn is_layout_scan(id: i64) -> bool {
    LAYOUT_SCANS.contains(&id)
}

/// Indique si un événement brut `(vk, scan, ext)` correspond à une touche fixe (indépendante du layout).
pub fn is_fixed_key(vk: u32, scan: u32, ext: bool) -> bool {
    if ext || scan == 0 {
        return true;
    }
    if matches!(
        vk,
        0x03 | 0x08..=0x0D
            | 0x10..=0x14
            | 0x1B
            | 0x20..=0x2E
            | 0x5B..=0x5F
            | 0x60..=0x6F
            | 0x70..=0x87
            | 0x90..=0x91
            | 0xA0..=0xB7
            | 0xFA
            | 0xFB
    ) {
        return true;
    }
    matches!(scan, 0x01 | 0x0E | 0x0F | 0x1C | 0x1D | 0x2A | 0x36..=0x55 | 0x57..=0x58)
}

/// Identifiant physique / VK (utilisé pour les touches fixes et en repli).
pub fn physical_key_id(vk: u32, scan: u32, ext: bool) -> i64 {
    if scan == 0 || matches!(vk, 0x03 | 0x13 | 0x2C | 0x5F | 0x7C..=0x87 | 0xA6..=0xB7 | 0xFA | 0xFB) {
        0x200 + vk as i64
    } else {
        (scan as i64 & 0xFF) | if ext { 0x100 } else { 0 }
    }
}

/// Indique si `id` correspond à une touche du pavé numérique.
pub fn is_numpad_key(id: i64) -> bool {
    matches!(id, 0x037 | 0x047..=0x053 | 0x11C | 0x135)
}

/// Nom français d'une touche fixe (indépendante du layout).
pub fn fixed_name(id: i64) -> Option<&'static str> {
    Some(match id {
        0x001 => "Échap", 0x00E => "Retour", 0x00F => "Tab", 0x01C => "Entrée",
        0x01D | 0x11D => "Ctrl", 0x02A | 0x036 => "Maj",
        0x037 => "*", 0x038 => "Alt", 0x039 => "Espace", 0x03A => "Verr Maj",
        0x03B => "F1", 0x03C => "F2", 0x03D => "F3", 0x03E => "F4", 0x03F => "F5", 0x040 => "F6",
        0x041 => "F7", 0x042 => "F8", 0x043 => "F9", 0x044 => "F10", 0x057 => "F11", 0x058 => "F12",
        0x045 => "Verr Num", 0x046 => "Arrêt défil", 0x213 => "Pause", 0x22C => "Impr",
        0x047 => "7", 0x048 => "8", 0x049 => "9", 0x04A => "-", 0x04B => "4", 0x04C => "5",
        0x04D => "6", 0x04E => "+", 0x04F => "1", 0x050 => "2", 0x051 => "3", 0x052 => "0",
        0x053 => ".", 0x11C => "Entrée", 0x135 => "/",
        0x138 => "Alt Gr", 0x147 => "Origine", 0x149 => "Pg préc.", 0x14F => "Fin",
        0x151 => "Pg suiv.", 0x152 => "Inser", 0x153 => "Suppr",
        0x15B | 0x15C => "Win", 0x15D => "Menu",
        0x148 => "Haut", 0x150 => "Bas", 0x14B => "Gauche", 0x14D => "Droite",
        0x27C => "F13", 0x27D => "F14", 0x27E => "F15", 0x27F => "F16", 0x280 => "F17", 0x281 => "F18",
        0x282 => "F19", 0x283 => "F20", 0x284 => "F21", 0x285 => "F22", 0x286 => "F23", 0x287 => "F24",
        0x2AD => "Muet", 0x2AE => "Vol -", 0x2AF => "Vol +", 0x2B0 => "Piste +", 0x2B1 => "Piste -",
        0x2B2 => "Stop", 0x2B3 => "Lecture", 0x2B4 => "Mail", 0x2B5 => "Média",
        0x2B6 => "App 1", 0x2B7 => "App 2",
        0x2A6 => "Nav. préc.", 0x2A7 => "Nav. suiv.", 0x2A8 => "Actualiser", 0x2A9 => "Nav. stop",
        0x2AA => "Recherche", 0x2AB => "Favoris", 0x2AC => "Accueil", 0x25F => "Veille",
        0x203 => "Ctrl+Pause", 0x2FA => "Play", 0x2FB => "Zoom",
        _ => return None,
    })
}

/// Dispositions de clavier intégrées.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    QwertyUs,
    QwertyIso,
    AzertyFr,
    AzertyBe,
    QwertzDe,
}

impl Layout {
    pub const ALL: [Layout; 5] = [
        Layout::QwertyUs,
        Layout::QwertyIso,
        Layout::AzertyFr,
        Layout::AzertyBe,
        Layout::QwertzDe,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Layout::QwertyUs => "QWERTY (US)",
            Layout::QwertyIso => "QWERTY (ISO)",
            Layout::AzertyFr => "AZERTY (FR)",
            Layout::AzertyBe => "AZERTY (BE)",
            Layout::QwertzDe => "QWERTZ (DE)",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Layout::QwertyUs => "qwerty-us",
            Layout::QwertyIso => "qwerty-iso",
            Layout::AzertyFr => "azerty-fr",
            Layout::AzertyBe => "azerty-be",
            Layout::QwertzDe => "qwertz-de",
        }
    }

    pub fn from_code(s: &str) -> Option<Layout> {
        match s.trim().to_ascii_lowercase().as_str() {
            "qwerty-us" | "qwerty_us" | "us" | "qwerty" => Some(Layout::QwertyUs),
            "qwerty-iso" | "qwerty_iso" | "iso" | "uk" => Some(Layout::QwertyIso),
            "azerty-fr" | "azerty_fr" | "fr" | "azerty" => Some(Layout::AzertyFr),
            "azerty-be" | "azerty_be" | "be" => Some(Layout::AzertyBe),
            "qwertz-de" | "qwertz_de" | "de" | "qwertz" => Some(Layout::QwertzDe),
            _ => None,
        }
    }

    pub fn iso(self) -> bool {
        self != Layout::QwertyUs
    }

    /// Caractère de base (sans Maj) produit par un scancode physique sous ce layout.
    pub fn char_for_scan(self, scan: i64) -> Option<char> {
        let o = match self {
            Layout::AzertyFr => az_fr(scan),
            Layout::AzertyBe => az_be(scan).or_else(|| az_fr(scan)),
            Layout::QwertzDe => qwertz(scan),
            Layout::QwertyIso => match scan {
                0x02B => Some('#'),
                0x056 => Some('\\'),
                _ => None,
            },
            Layout::QwertyUs => match scan {
                0x056 => Some('\\'),
                _ => None,
            },
        };
        o.or_else(|| us(scan))
    }

    /// Identifiant v6 correspondant à un scancode physique sous ce layout.
    pub fn key_id_for_scan(self, scan: i64) -> i64 {
        self.char_for_scan(scan).map(char_key_id).unwrap_or(scan)
    }

    /// Libellé affiché sur la touche correspondant au scancode physique `scan`.
    pub fn label_for_scan(self, scan: i64) -> Option<String> {
        self.char_for_scan(scan).map(char_label)
    }

    /// Table de correspondance `(old_scan, new_char_key_id, key_name)` pour la migration v5 -> v6.
    pub fn to_migration_layout(self) -> MigrationLayout {
        let map = LAYOUT_SCANS
            .iter()
            .filter_map(|&sc| {
                let c = self.char_for_scan(sc)?;
                Some((sc, char_key_id(c), char_label(c)))
            })
            .collect();
        MigrationLayout {
            code: self.code().to_string(),
            name: self.name().to_string(),
            iso: self.iso(),
            preset: Some(self),
            map,
        }
    }
}

/// Définition complète d'un layout pour la migration v5 -> v6 (préréglage intégré ou layout Windows personnalisé).
#[derive(Clone, Debug)]
pub struct MigrationLayout {
    pub code: String,
    pub name: String,
    pub iso: bool,
    pub preset: Option<Layout>,
    /// Liste de `(ancien_scancode, nouvel_id_v6, nom_touche)`.
    pub map: Vec<(i64, i64, String)>,
}

impl MigrationLayout {
    pub fn from_preset(layout: Layout) -> Self {
        layout.to_migration_layout()
    }

    pub fn from_chars(code: impl Into<String>, name: impl Into<String>, iso: bool, entries: &[(i64, char)]) -> Self {
        let map = entries
            .iter()
            .map(|&(sc, c)| (sc, char_key_id(c), char_label(c)))
            .collect();
        Self {
            code: code.into(),
            name: name.into(),
            iso,
            preset: None,
            map,
        }
    }

    /// Renvoie `(new_id, label)` pour un ancien scancode, ou `None` s'il s'agit d'une touche fixe.
    pub fn resolve_scan(&self, scan: i64) -> Option<(i64, &str)> {
        self.map.iter().find(|(s, _, _)| *s == scan).map(|(_, id, nm)| (*id, nm.as_str()))
    }

    /// Vérifie si ce mapping correspond exactement aux 47/48 touches principales d'un préréglage intégré.
    pub fn matches_preset(&self, layout: Layout) -> bool {
        let mut matched = 0usize;
        for &(sc, new_id, _) in &self.map {
            // 0x056 n'existe pas sur ANSI, on compare surtout les 47 touches communes.
            if !layout.iso() && sc == 0x056 {
                continue;
            }
            if layout.key_id_for_scan(sc) != new_id {
                return false;
            }
            matched += 1;
        }
        matched >= 40
    }
}

fn us(scan: i64) -> Option<char> {
    Some(match scan {
        0x029 => '`', 0x002 => '1', 0x003 => '2', 0x004 => '3', 0x005 => '4', 0x006 => '5', 0x007 => '6', 0x008 => '7',
        0x009 => '8', 0x00A => '9', 0x00B => '0', 0x00C => '-', 0x00D => '=',
        0x010 => 'q', 0x011 => 'w', 0x012 => 'e', 0x013 => 'r', 0x014 => 't', 0x015 => 'y', 0x016 => 'u', 0x017 => 'i',
        0x018 => 'o', 0x019 => 'p', 0x01A => '[', 0x01B => ']', 0x02B => '\\',
        0x01E => 'a', 0x01F => 's', 0x020 => 'd', 0x021 => 'f', 0x022 => 'g', 0x023 => 'h', 0x024 => 'j', 0x025 => 'k',
        0x026 => 'l', 0x027 => ';', 0x028 => '\'',
        0x056 => '<', 0x02C => 'z', 0x02D => 'x', 0x02E => 'c', 0x02F => 'v', 0x030 => 'b', 0x031 => 'n', 0x032 => 'm',
        0x033 => ',', 0x034 => '.', 0x035 => '/',
        _ => return None,
    })
}

fn az_fr(scan: i64) -> Option<char> {
    Some(match scan {
        0x029 => '²', 0x002 => '&', 0x003 => 'é', 0x004 => '"', 0x005 => '\'', 0x006 => '(', 0x007 => '-', 0x008 => 'è',
        0x009 => '_', 0x00A => 'ç', 0x00B => 'à', 0x00C => ')', 0x00D => '=',
        0x010 => 'a', 0x011 => 'z', 0x01A => '^', 0x01B => '$', 0x02B => '*',
        0x01E => 'q', 0x027 => 'm', 0x028 => 'ù', 0x056 => '<',
        0x02C => 'w', 0x032 => ',', 0x033 => ';', 0x034 => ':', 0x035 => '!',
        _ => return None,
    })
}

fn az_be(scan: i64) -> Option<char> {
    Some(match scan {
        0x007 => '§', 0x009 => '!', 0x00C => ')', 0x00D => '-', 0x01A => '^', 0x01B => '$', 0x02B => 'µ',
        0x033 => ';', 0x034 => ':', 0x035 => '=',
        _ => return None,
    })
}

fn qwertz(scan: i64) -> Option<char> {
    Some(match scan {
        0x029 => '^', 0x00C => 'ß', 0x00D => '´', 0x015 => 'z', 0x02C => 'y', 0x01A => 'ü', 0x01B => '+', 0x02B => '#',
        0x027 => 'ö', 0x028 => 'ä', 0x056 => '<', 0x035 => '-',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_layouts_cover_all_48_scans() {
        for layout in Layout::ALL {
            for sc in LAYOUT_SCANS {
                assert!(layout.char_for_scan(sc).is_some(), "{layout:?} missing scan 0x{sc:X}");
            }
            let drawn_scans: Vec<i64> = LAYOUT_SCANS
                .iter()
                .copied()
                .filter(|&sc| layout.iso() || sc != 0x056)
                .collect();
            let ids: HashSet<i64> = drawn_scans.iter().map(|&sc| layout.key_id_for_scan(sc)).collect();
            assert_eq!(ids.len(), drawn_scans.len(), "{layout:?} has duplicate char IDs");
        }
    }

    #[test]
    fn canonical_case_matches_across_layouts() {
        assert_eq!(char_key_id('a'), char_key_id('A'));
        assert_eq!(char_key_id('ü'), char_key_id('Ü'));
        assert_eq!(char_key_id('é'), char_key_id('É'));
        assert_eq!(Layout::QwertyUs.key_id_for_scan(0x01E), Layout::AzertyFr.key_id_for_scan(0x010)); // A
        assert_eq!(Layout::QwertyUs.key_id_for_scan(0x010), Layout::AzertyFr.key_id_for_scan(0x01E)); // Q
        assert_eq!(Layout::QwertyUs.key_id_for_scan(0x02C), Layout::AzertyFr.key_id_for_scan(0x011)); // Z
        assert_eq!(Layout::QwertyUs.key_id_for_scan(0x02C), Layout::QwertzDe.key_id_for_scan(0x015)); // Z
        assert_eq!(Layout::QwertyUs.key_id_for_scan(0x032), Layout::AzertyFr.key_id_for_scan(0x027)); // M
        assert_eq!(char_label('a'), "A");
        assert_eq!(char_label('é'), "é");
        assert_eq!(char_label('ü'), "Ü");
        assert_eq!(char_label('ß'), "ß");
    }

    #[test]
    fn layout_scans_are_never_fixed() {
        for sc in LAYOUT_SCANS {
            assert!(!is_fixed_key(0x41, sc as u32, false), "scan 0x{sc:X} marked fixed");
        }
        for fixed_sc in [0x01u32, 0x0E, 0x0F, 0x1C, 0x1D, 0x2A, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x45, 0x47, 0x53, 0x57, 0x58] {
            assert!(is_fixed_key(0, fixed_sc, false), "fixed scan 0x{fixed_sc:X} not marked fixed");
        }
    }
}
