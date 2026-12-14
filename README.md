# KeyStats

**Les statistiques de votre clavier et de votre souris, 100 % en local.**

KeyStats tourne discrètement près de l'horloge Windows et compte ce que vous tapez et cliquez, logiciel par logiciel. Un clic sur l'icône ouvre un tableau de bord pour voir où passent vos frappes et vos clics.

## Ce que vous obtenez

- **Une frise du temps** : l'activité par période, avec une couleur par logiciel. Zoom, sélection d'une plage, filtre par logiciel.
- **L'onglet Clavier** : carte de chaleur des touches (enregistrées selon la disposition active du clavier, pas la position physique), nombre de pressions, durée d'appui, raccourcis les plus utilisés.
- **L'onglet Souris** : carte de chaleur des clics sur l'écran, filtre par bouton (gauche, droit, milieu), molette, statistiques par zone sélectionnée.

## Léger et discret

| | |
|---|---|
| Mémoire en tâche de fond | **moins de 3 Mo** (enregistreur ≈ 1 Mo, icône ≈ 1,7 Mo) |
| Processeur | ≈ 0 % |
| Disque | une petite écriture par minute |
| Tableau de bord | ouvert à la demande seulement (≈ 80 Mo tant qu'il est ouvert) |

Fermer le tableau de bord libère sa mémoire : l'enregistrement, lui, continue.

## Vie privée

KeyStats **compte**, il n'espionne pas.

- Il ne garde ni le texte tapé, ni l'ordre des touches : on ne peut pas reconstituer un mot de passe ou un message.
- Il ne garde pas le titre des fenêtres, seulement le nom du programme (par exemple `chrome.exe`).
- Les mouvements de souris ne sont pas enregistrés, seulement les clics (dans une grille de cases, pas au pixel).
- Le presse-papiers n'est jamais lu.
- Aucune connexion réseau : tout reste sur votre PC, dans `%APPDATA%\KeyStats\stats.db`.

## Installation

Windows 10 ou 11. Aucun droit administrateur nécessaire.

1. Téléchargez **`KeyStats-Setup-1.1.2.exe`** depuis la page [Releases](../../releases) du dépôt.
2. Double-cliquez, puis suivez l'assistant. Vous pouvez cocher « Lancer KeyStats au démarrage de Windows ».
3. À la fin, laissez « Lancer KeyStats maintenant » coché.

L'icône KeyStats apparaît près de l'horloge (si besoin, cliquez sur la flèche ^ et faites-la glisser dans la barre).

- **Clic gauche** sur l'icône : ouvre le tableau de bord.
- **Clic droit** : menu (arrêter ou démarrer l'enregistrement, lancer avec Windows, quitter).

Vos données historiques d'une ancienne version de KeyStats sont reprises après une sauvegarde automatique de la base (lors d'une mise à jour depuis la 1.0.0, un assistant vous permet de choisir la disposition sous laquelle vos anciennes touches ont été enregistrées).

### Version portable (sans installateur)

Copiez `keystats-tray.exe`, `keystats-core.exe` et `keystats-ui.exe` dans un même dossier, puis lancez `keystats-tray.exe`.

### Désinstaller

*Paramètres → Applications → KeyStats → Désinstaller*. Vos statistiques ne sont pas supprimées ; pour tout effacer, supprimez le dossier `%APPDATA%\KeyStats`.

## Compiler soi-même

Prérequis : [Rust](https://rustup.rs) (stable) avec les outils de build Visual Studio ; [Inno Setup](https://jrsoftware.org/isinfo.php) (facultatif, pour l'installateur).

```powershell
powershell -ExecutionPolicy Bypass -File .\build-release.ps1
```

Le script compile tout, rassemble les programmes dans `dist\` et, si Inno Setup est installé, crée `dist\KeyStats-Setup-<version>.exe`.

## Comment c'est fait

Trois petits programmes, dans `crates\` :

| Programme | Rôle |
|---|---|
| `keystats-core` | Enregistreur : compte les touches et les clics, écrit dans la base une fois par minute. Aucune interface. |
| `keystats-tray` | Icône de la barre des tâches : lance l'enregistreur, ouvre le tableau de bord, gère le démarrage avec Windows. |
| `keystats-ui` | Tableau de bord (Rust + egui). Lit la base en lecture seule. |

Les deux autres dossiers : `keystats-db` (accès à la base SQLite et migrations de schéma) et `keystats-migrate` (outil de migration manuelle : `keystats-migrate [--layout <layout>] [chemin\stats.db]`).

Pour contribuer : une nouvelle migration s'ajoute dans `MIGRATIONS` (`crates/keystats-db/src/lib.rs`) ; une nouvelle source d'événements est une variante de `Raw` (`hooks.rs`) traitée dans `worker.rs`.
