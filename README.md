# Rublens

Prix des objets d'Escape from Tarkov en overlay, pour Windows (jeu en version 1.3.5).

<p align="center"><img src="docs/img/in-game.jpg" alt="Carte de prix à côté de l'infobulle d'un objet dans le stash" width="820"></p>

Survolez un objet : une carte affiche son prix flea récent, sa moyenne sur 24 h, le meilleur marchand et l'endroit où le vendre. La carte s'affiche à côté de l'objet, sans prendre le focus du jeu.

## Fonctionnalités

### Trois façons de lire un objet

- **Scan automatique.** Le curseur s'arrête sur un objet, la carte apparaît. Elle disparaît quand le curseur s'en va. Seules les lectures sûres s'affichent.
- **Shift+clic.** Lit le nom court imprimé sur l'icône, sans attendre l'infobulle. Le clic passe normalement au jeu.
- **F4 / Shift+F4.** Lit l'infobulle ou la fenêtre d'inspection ouverte. Sur une fenêtre d'inspection, la carte se colle en haut, du côté où il reste de la place.

Une fois affichée, la carte ne bouge plus tant que vous restez sur l'objet, même quand l'infobulle du jeu apparaît.

### Flea ou marchand

<p align="center">
  <img src="docs/img/card-flea.png" alt="Carte conseillant le flea" width="380">
  <img src="docs/img/card-trader.png" alt="Carte conseillant le marchand" width="360">
</p>

La première ligne de la carte dit où vendre. Le calcul déduit la taxe du flea, avec la formule du jeu et les taux de l'API.

- Le flea est conseillé s'il rapporte au moins 10 % de plus que le meilleur marchand, taxe déduite. Le seuil se règle, ainsi qu'un gain minimum en roubles.
- Sinon, la carte conseille le marchand et donne l'écart.
- La taxe tient compte du niveau du centre de renseignement et de la compétence « gestion de la planque ».

Exemple : la LEDX se vend 563 333 ₽ au flea. La taxe de 85 220 ₽ laisse 478 113 ₽, moins que les 494 700 ₽ de Therapist. La carte conseille donc Therapist.

### Carte ou panneau fixe

<p align="center"><img src="docs/img/settings-display.png" alt="Onglet Affichage des réglages, mode panneau fixe" width="760"></p>

La carte s'affiche à côté de l'objet par défaut. En mode panneau, les prix s'affichent toujours au même endroit de l'écran. Pour placer le panneau, faites-le glisser sur le plan des réglages, ou directement en jeu une fois déverrouillé. Verrouillé, il laisse passer les clics.

### Réglages

<p align="center"><img src="docs/img/settings-scan.png" alt="Onglet Scan des réglages" width="760"></p>

<p align="center"><img src="docs/img/settings-content.png" alt="Onglet Contenu des réglages : seuil flea et taxe" width="760"></p>

Chaque modification s'applique tout de suite, sans redémarrer. L'aperçu montre la carte à sa taille réelle sur votre écran de jeu.

| Onglet | Contenu |
|---|---|
| Scan | lecture rapide, scan automatique et son délai, raccourcis |
| Affichage | carte ou panneau, côté, écart, durée, position du panneau |
| Apparence | taille, opacité, police, espacement |
| Contenu | lignes affichées, seuil flea ou marchand, taxe flea |
| Général | mode PvP ou PvE, langues, actualisation des prix, mises à jour |

La langue du jeu, la résolution et l'échelle de l'interface sont détectées automatiquement. Les textes de l'application existent en français et en anglais.

## Installation

1. Téléchargez `rublens.exe` depuis la page [Releases](https://github.com/Fofonew/rublens/releases/latest).
2. Mettez le jeu en **Fenêtré sans bordure**.
3. Lancez `rublens.exe`. Une carte « prêt » s'affiche, puis l'application se range dans la zone de notification, sous l'icône ₽.

Aucune installation n'est nécessaire. Pour une version portable, déposez un fichier `portable.flag` à côté de l'exécutable : réglages et cache iront dans un dossier `data\` à côté de lui.

## Utilisation

| Action | Par défaut |
|---|---|
| Lecture rapide (nom court de l'icône) | Shift+clic |
| Activer ou couper le scan automatique | Ctrl+Alt+A |
| Objet survolé (infobulle) | F4 |
| Fenêtre d'inspection | Shift+F4 |
| Basculer PvP / PvE | Ctrl+Alt+P |
| Ouvrir les réglages | double-clic sur l'icône ₽ |

Les raccourcis ne sont actifs que lorsque le jeu est au premier plan. Le clic droit sur l'icône ₽ donne accès au mode, au scan automatique, au panneau, aux réglages, à l'actualisation des prix et aux journaux.

## Mises à jour

L'application vérifie les nouvelles versions au démarrage, puis toutes les 12 h. Une mise à jour disponible apparaît en haut du menu de l'icône ₽. Rien ne s'installe sans votre clic. Le fichier téléchargé est vérifié (taille, empreinte SHA-256) avant de remplacer l'ancien, puis l'application redémarre.

## Données et vie privée

- Les prix viennent de [tarkov.dev](https://tarkov.dev). Ils sont gardés en cache et restent disponibles hors ligne.
- Aucun compte n'est demandé. Aucune donnée personnelle n'est envoyée.
- L'application lit seulement l'image de la fenêtre du jeu, au moment d'un scan. Elle ne lit pas la mémoire du jeu, n'y injecte rien et ne simule aucune touche.
- Les captures ne sont pas enregistrées.

## Ressources

| | |
|---|---|
| Exécutable | un seul fichier de 9 Mo |
| Mémoire en jeu | environ 45 Mo de mémoire privée |
| Lecture d'un objet | environ 20 ms, capture comprise |

L'overlay est dessiné en natif (Direct2D), sans navigateur embarqué. La fenêtre de réglages tourne dans un processus à part, fermé avec elle.

## Fichiers

- Réglages : `%APPDATA%\Rublens\config\config.toml`. Le fichier est commenté et relu dès que vous l'enregistrez.
- Journal : `%LOCALAPPDATA%\Rublens\data\logs\rublens.log`.

```sh
rublens --check      # diagnostic sans rien afficher : jeu, langue, données, raccourcis
rublens --settings   # fenêtre de réglages
rublens --console    # journal aussi dans la console
```

## Développement

Le code est en Rust. La compilation, les outils de mesure, la CI et la publication sont décrits dans [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). L'étude des technologies et la feuille de route sont dans [PLAN.md](PLAN.md).

Inspiré de [RatScanner](https://github.com/RatScanner/RatScanner). Données de prix : [tarkov.dev](https://tarkov.dev). Licence [MIT](LICENSE).

Rublens est un outil indépendant, sans lien avec Battlestate Games.
