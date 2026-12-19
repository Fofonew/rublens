# Développement

Rust 2024, Windows uniquement. L'étude des technologies, les mesures et la feuille de route sont dans [PLAN.md](../PLAN.md).

## Construire et vérifier

```sh
cargo build --release                                 # exécutables dans target/release/
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Si `rublens.exe` tourne, Windows refuse de l'écraser (« Accès refusé »). Renommez-le avant de recompiler : il continue de tourner sous son nouveau nom.

## Organisation

| Crate | Rôle |
|---|---|
| `ts-core` | logique pure : recherche floue, prix, taxe flea, conseil de vente |
| `ts-data` | téléchargement et cache des données tarkov.dev, snapshot embarqué |
| `ts-config` | réglages : valeurs par défaut, validation, fichier `config.toml` |
| `ts-platform` | fenêtre du jeu, langue, résolution, processus |
| `ts-capture` | capture de la fenêtre du jeu |
| `ts-vision` | détection de l'infobulle, de la fenêtre d'inspection et du nom court |
| `ts-ocr` | OCR de Windows (Windows.Media.Ocr) |
| `ts-input` | raccourcis et lecture de la souris, sans crochet |
| `ts-overlay` | carte et panneau (Win32, Direct2D, DirectWrite) |
| `ts-scan` | chaîne de scan et minuterie du scan automatique |
| `ts-update` | manifeste, téléchargement vérifié, remplacement de l'exécutable |
| `apps/rublens` | l'application ; fenêtre de réglages (egui) avec `--settings` |
| `apps/ts-bench` | mesures et diagnostics |
| `apps/ts-collector` | collecte de captures de référence |

## Vérifier un rendu sans fenêtre

```sh
rublens --preview "Graphics card" carte.png    # carte d'un objet avec les vrais prix
rublens --readme-images docs/img               # images du README
```

`--readme-images` rend hors écran la fenêtre de réglages (rastérisation logicielle des triangles d'egui) et les cartes de trois objets. Rien ne s'affiche : la commande peut tourner pendant une partie. L'image `docs/img/in-game.jpg` est un montage fait à la main : une capture du stash recadrée, sans pseudo ni solde, et la carte `card-scissors.png` placée comme l'application la place.

## `ts-bench`

```sh
ts-bench env                          # ce qui est détecté : langue du jeu, mode d'affichage, écrans, HDR, échelle de l'UI
ts-bench data                         # télécharge ou revalide les prix et affiche les temps
ts-bench price "Graphics card"        # prix flea, moyenne 24 h, taxe, meilleur marchand, conseil de vente
ts-bench search "Salewa flrst ald"    # recherche floue (simule une lecture OCR imparfaite)
ts-bench match-bench --noise 0.08     # robustesse de la recherche face au bruit OCR
ts-bench snapshot                     # régénère les données embarquées (crates/ts-data/snapshot)
ts-bench detect captures/session_…    # rejoue les détecteurs sur un dossier de captures
ts-bench ocr captures/session_…       # compare les réglages d'OCR sur les infobulles et titres détectés
ts-bench scan captures/session_…      # rejoue la chaîne de l'application avec la vraie position du curseur
ts-bench probe                        # ce que voit la collecte automatique (lecture seule)
```

Options communes : `--mode regular|pve` et `--lang fr`. Par défaut, la langue est celle du jeu, lue dans `Game.ini`.

## `ts-collector`

```sh
ts-collector --auto    # collecte automatique pendant que vous jouez
```

En mode automatique, l'outil enregistre chaque nouvelle infobulle ou fenêtre d'inspection dès que le curseur s'immobilise dans un menu du jeu. Il enregistre aussi l'écran entier de temps en temps. Aucune touche n'est simulée. Rien n'est capturé en raid, ni quand le jeu n'est pas au premier plan. Réglages : section `[collector.auto]` de `config.toml`.

| Touche | Capture |
|---|---|
| F7 | infobulle : survolez un objet, attendez l'infobulle, appuyez |
| F8 | fenêtre d'inspection, curseur dessus |
| F9 | icône, curseur sur l'objet dans l'inventaire |
| F10 | écran entier |

Les captures sont limitées à la fenêtre du jeu. Chacune produit :
- un PNG ;
- un JSON de métadonnées : échelle de l'UI, DPI, HDR, langue, position du curseur, éléments détectés.

Elles sont rangées dans `captures/session_<horodatage>/`, avec un `manifest.jsonl`. Ce dossier est exclu du dépôt : les captures peuvent montrer le pseudo ou le solde.

## Releases et CI

- `.github/workflows/ci.yml` : à chaque push sur `main` et à chaque pull request, vérifie le format, lance clippy (`-D warnings`) et les tests, sous Windows.
- `.github/workflows/release.yml` : sur un tag `vX.Y.Z` égal à la version de `Cargo.toml`, il rafraîchit le snapshot des prix, teste et compile, puis publie `rublens.exe` et `latest.json` dans les releases du dépôt.

```sh
# Version dans Cargo.toml ([workspace.package]), puis :
git tag v0.2.0 && git push origin v0.2.0
```

L'application lit `latest.json` sur la dernière release du dépôt pour proposer les mises à jour. Les jobs tournent sur les runners Windows de GitHub, gratuits pour un dépôt public. Aucun runner auto-hébergé : une pull request venue d'un fork exécuterait son code sur la machine du runner.
