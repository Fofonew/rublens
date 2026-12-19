# Rublens : étude technique et plan

> Cible : Windows 10/11 x64, Escape from Tarkov **1.3.5.0** (Unity 6, DX12, RenderStack, sorti le 24/11/2026).
> Fonction principale : connaître instantanément le prix d'un objet (flea récent, moyenne 24 h, meilleur marchand) à partir de son **icône**, de son **infobulle au survol** ou de sa **fenêtre d'inspection**.

---

## 1. Ce qu'on apprend de RatScanner (v3.10.3 / v4.0.0-beta)

**Stack actuelle :** C# .NET 11, WPF, **Blazor WebView (WebView2) + MudBlazor** pour l'UI, WinForms en plus, la lib maison **RatEye** (OpenCvSharp4 en template matching + Tesseract pour l'OCR) et RatStash (base d'objets).

| Constat | Cause technique | Ce qu'on fait différemment |
|---|---|---|
| Lourd (RAM, démarrage) | Runtime .NET + WPF + WinForms + **un Chromium complet (WebView2)** pour afficher quelques chiffres | Binaire natif sans runtime, UI native |
| Crashs WebView2 (#785, #699, #694, #677) | Dépendance au runtime WebView2 installé sur la machine | Aucune WebView |
| Crash au premier démarrage sans cache (#722, #790, #819, #897) | Données récupérées en ligne au démarrage, pas de repli | Instantané des données **embarqué dans le binaire** et cache disque, l'app démarre toujours |
| Saccades et CPU pendant l'auto-scan (#595) | Hook souris **synchrone** qui bloque l'entrée | `RegisterHotKey` + Raw Input, aucun hook bloquant |
| Rectangles de largeur 0, « Parameter is not valid » (#896, #770, #727) | Calculs de zones fragiles avec `System.Drawing` | Géométrie validée et bornée, tests sur captures réelles |
| Infobulle décalée en 4K, DSR cassé (#709, #642) | Mauvaise gestion du DPI et de l'échelle | Per-Monitor DPI v2, échelle UI déduite de la résolution du jeu |
| Scan de nom raté sur fond clair (#660) | Seuillage fixe avant Tesseract | Prétraitement adaptatif et OCR plus robuste |
| Clés et icônes partagées mal reconnues, mauvais résultats en haut du stash | Template matching pixel à pixel, sensible à la lumière | Reconnaissance par **embedding** + lecture du nom court affiché sur l'icône |

**À reprendre :** l'approche 100 % externe (capture d'écran, aucune lecture mémoire), les données de tarkov.dev, les deux modes nom/icône.

### Et Blitz ?
De mémoire, Blitz.gg proposait dans son app un price-check **au survol + touche**, sans ouvrir l'inspection. Je n'ai pas pu confirmer par recherche quand ni pourquoi le module Tarkov a disparu. Leur idée UX reste la plus fluide : survoler l'objet, l'infobulle native du jeu affiche son nom complet, on la lit. Tarkov Pilot et Tarkov Bazaar (Overwolf) font la même chose. **On en fait notre mode principal** (voir §3).

---

## 2. Objectifs de performance (à valider en phase 0)

| Indicateur | Cible |
|---|---|
| CPU au repos | ≈ 0 % (aucune boucle de capture, tout est déclenché à la demande) |
| RAM au repos | < 50 Mo (< 100 Mo avec le modèle d'icônes chargé) |
| Latence touche → overlay, mode texte | < 100 ms |
| Latence touche → overlay, mode icône | < 150 ms |
| Distribution | 1 exe portable, ~10-20 Mo hors modèle, **aucune dépendance à installer** |
| Démarrage | < 1 s, fonctionne hors ligne avec les derniers prix connus |

---

## 3. Modes de détection

1. **Infobulle au survol + touche** (mode principal, inspiré de Blitz) : on survole un objet, on appuie sur une touche, on capture une petite zone autour du curseur, on lit le nom par OCR et on le compare au dictionnaire des noms d'objets. Aucun clic en plus, ça marche aussi pour les armes (prix de base).
2. **Fenêtre d'inspection** : touche ou clic quand l'inspection est ouverte. On localise l'en-tête de la fenêtre près du curseur (bouton de fermeture et bandeau de titre), puis OCR du titre.
3. **Icône** : modificateur + clic, ou touche, sur un objet de l'inventaire. On découpe la case, puis on combine :
   - la **taille en cases** (filtre : l'API donne `width`/`height` de chaque objet) ;
   - l'**OCR du nom court** imprimé en haut à droite de chaque icône (règle le cas des clés) ;
   - une **similarité visuelle** par embedding, comparée aux icônes officielles (`gridImageLink`).

**Point clé :** le vocabulaire est fermé (~4 000 objets). On n'a pas besoin d'un OCR parfait, seulement d'un OCR « assez bon » suivi d'un **appariement flou** (Jaro-Winkler / Levenshtein + index de trigrammes) sur les noms et noms courts, dans la langue du jeu. On montre un indice de confiance, et en cas de doute on propose les 2-3 meilleurs candidats.

---

## 4. Comparatif des technologies

### 4.1 Langage

| Option | + | − | Verdict |
|---|---|---|---|
| **Rust** | Binaire natif sans runtime, RAM minimale, pas de GC (latence stable), crate officielle Microsoft `windows` (Win32 + WinRT : OCR, capture, DPI), écosystème ML (`ort`, `tract`) | Courbe d'apprentissage, compilation plus lente, UI moins mûre qu'en C# | ✅ **Recommandé** |
| C# / .NET 9-11 | Très productif, accès WinRT trivial, c'est la stack de RatScanner | Runtime ~60-80 Mo de RAM, WPF incompatible avec NativeAOT, reproduit le profil « lourd » | ❌ |
| C++ (Win32 + Dear ImGui / Direct2D) | Le plus léger possible, contrôle total | Sécurité mémoire, outillage (deps, build) pénible, moins productif | ⚠️ trop coûteux à maintenir |
| Python (OpenCV, PyQt) | Prototypage très rapide | Distribution lourde (PyInstaller 100+ Mo), lent, GIL | Seulement pour le banc d'essai et l'entraînement ML |
| TS + Tauri / Electron / Overwolf | UI web moderne et facile | WebView2/Chromium (justement ce qui casse RatScanner), 100-300 Mo de RAM, l'overlay click-through est capricieux | ❌ |

### 4.2 Capture d'écran

| Option | + | − | Verdict |
|---|---|---|---|
| **DXGI Desktop Duplication** | GPU, rapide, capture tout le bureau composé (jeu en borderless), pas de bordure jaune | Session à garder ouverte par écran, à recréer en cas de changement de mode | ✅ principal (crate `windows-capture`) |
| Windows.Graphics.Capture (WGC) | API moderne, peut viser une fenêtre précise | Pensée pour le flux continu, bordure jaune sur Win10 (désactivable sur Win11) | Alternative |
| GDI `BitBlt` | Trivial, aucune session | Lent sur les grandes zones, parfois noir ou périmé avec DX12/HDR | Repli de secours |

Dans tous les cas on ne capture qu'**une petite zone** autour du curseur, **une seule fois par scan**. Il faut gérer le **HDR** (trames FP16, conversion en sRGB). Plein écran exclusif : l'overlay ne s'affiche pas par-dessus, il faut **Borderless/Fenêtré** (même contrainte que RatScanner).

### 4.3 OCR (infobulle, inspection, nom court)

| Option | Poids | + | − | Verdict |
|---|---|---|---|---|
| **Windows.Media.Ocr** (intégré à Windows) | 0 Mo | Gratuit, rapide, aucune dépendance, multilingue (packs de langue Windows) | Moins bon sur le petit texte et sur la police Bender condensée | ✅ premier choix, à mesurer |
| **PaddleOCR (PP-OCR mobile) via ONNX** | ~10-15 Mo + runtime ONNX | Très précis, robuste aux fonds clairs, rapide sur CPU | Ajoute ONNX Runtime, pipeline détection/reconnaissance à intégrer | ✅ plan B si WinOCR ne suffit pas |
| Tesseract | ~30 Mo + données | Modèle Bender déjà entraîné par RatScanner | Lent, sensible au prétraitement (cf. #660) | ❌ |
| Petit CRNN maison entraîné sur Bender | ~1-3 Mo | Ultra léger et spécialisé | Il faut un dataset et de l'entraînement | Option pour plus tard |

### 4.4 Reconnaissance d'icônes

| Option | + | − | Verdict |
|---|---|---|---|
| Template matching OpenCV (RatScanner) | Simple, sans entraînement | Sensible à l'échelle et à la lumière, lent sur des milliers de modèles, confond les icônes partagées | ❌ |
| Hash perceptuel / histogramme couleur | Très rapide, minuscule | Pas assez discriminant seul | ✅ pour reclasser rapidement les candidats |
| **Embedding CNN (MobileNetV3 / EfficientNet-Lite) + plus proche voisin** | Robuste au fond, à la lumière, aux petits changements de rendu (Unity 6), ~5-15 ms CPU, index de ~4 Mo | Il faut un fine-tuning (metric learning) sur des icônes **composées synthétiquement** sur fond de stash (grille, rareté, durabilité, quantité, coche FIR) | ✅ **recommandé** |
| **+ OCR du nom court** sur l'icône | Lève les ambiguïtés (clés, variantes) | Texte minuscule, il faut agrandir ×3 avant l'OCR | ✅ en complément |

Runtime ML : **`ort` (ONNX Runtime)**, chargé dynamiquement, CPU par défaut et DirectML en option. Alternatives plus légères : `tract` (100 % Rust, aucune DLL), ou Windows ML intégré à Windows. Le modèle n'est chargé **qu'au premier scan d'icône**.

> ⚠️ 1.3.5 (Unity 6 + RenderStack) peut avoir changé le rendu des icônes et du texte : tout modèle ou template antérieur au patch est suspect. Les images de tarkov.dev sont régénérées depuis le jeu ; on construit l'index à partir d'elles et on le reconstruit si leur hash change.

### 4.5 Interface (overlay + réglages)

| Option | + | − | Verdict |
|---|---|---|---|
| **egui / eframe** (backend glow) | Fenêtre transparente, click-through, toujours au premier plan et hors barre des tâches (`with_transparent`, `with_mouse_passthrough`, `with_always_on_top`, `with_taskbar(false)`), multi-fenêtres dans un seul processus, redessin à la demande, très productif | Style « outil » par défaut (il faut un vrai thème), rendu du texte un peu moins net que DirectWrite | ✅ **recommandé pour démarrer** |
| Slint | Rendu moderne et soigné d'emblée, déclaratif, léger | Click-through et overlay moins directs (passer par winit), licence à respecter (royalty-free avec attribution) | Alternative sérieuse |
| Win32 layered + Direct2D/DirectWrite | Le plus léger et le plus net possible, contrôle total | Beaucoup plus de code (layout, animations) | Plan B pour la seule carte d'overlay si egui déçoit |
| Tauri / WebView2 | UI web | Voir §1 | ❌ |

Architecture : la carte d'overlay passe derrière un trait `OverlayRenderer`, pour pouvoir passer d'egui à Direct2D sans toucher au reste. Fenêtre d'overlay : `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`. Elle ne prend **jamais le focus** au jeu.

### 4.6 Entrées

- Clavier : `RegisterHotKey` (aucun hook).
- Souris (mode clic) : **Raw Input** (`RIDEV_INPUTSINK`), lecture passive. Aucun `WH_MOUSE_LL` synchrone, ce qui corrige #595.

### 4.7 Données : on reprend l'approche de RatScanner, en corrigeant ses défauts

**Ce que fait RatScanner (`TarkovDevAPI.cs`), et qu'on garde :**
- Il utilise les **dumps JSON statiques** `https://json.tarkov.dev/{regular|pve}/{items|traders|tasks|hideout|maps}` plutôt que des requêtes GraphQL. Une requête par jeu de données suffit, et le CDN la met en cache.
- Les traductions viennent d'un fichier séparé `…/{endpoint}_{lang}` (ex. `items_fr`), appliqué par-dessus les données de base. 16 langues : cs, de, en, es, fr, hu, it, ja, ko, pl, pt, ro, ru, sk, tr, zh.
- Au démarrage, il charge le cache disque **marqué comme expiré**, affiche tout de suite les données, puis rafraîchit en arrière-plan (stale-while-revalidate).
- Deux requêtes identiques simultanées n'en font qu'une (single-flight, `PendingRequests`).
- En cas d'échec réseau, il garde les anciennes données et retente 30 s plus tard, sans marteler le serveur.
- Les caches sont séparés par langue et par mode de jeu (`items_{lang}_{mode}`).

**Ce qu'on corrige** (mesuré le 19/12/2026 : `items` pèse 17,3 Mo bruts, 1,8 Mo en gzip, téléchargé en 0,18 s) :

| Défaut RatScanner | Notre version |
|---|---|
| TTL des items d'**1 h** : le « prix flea récent » peut avoir 1 h de retard | Rafraîchissement des prix toutes les ~5 min (réglable) via **GET conditionnel ETag** : le serveur renvoie `ETag` et `Last-Modified`, et `If-None-Match` donne bien un **304**, donc ça ne coûte presque rien quand rien n'a changé |
| Premier lancement sans cache : `.Wait()` bloquant, puis crash si pas de réseau (#722, #790, #897) | **Snapshot embarqué dans l'exe** : on ne démarre jamais sans données |
| JSON de 17 Mo parsé en DOM (`JObject`) puis reconverti, pic mémoire énorme (ils forcent même une compaction du LOH) | Désérialisation **en flux** (serde) vers des structs typées qui ne gardent que les champs utiles |
| Traductions récupérées en synchrone (`.GetAwaiter().GetResult()`) au milieu de l'async | Tout est async, données de base et traductions récupérées en parallèle |
| `GetItems()` **copie tout le tableau** (~4 000 objets) à chaque appel, puis recherche linéaire par id | **Snapshot immuable** partagé (`Arc`), remplacé d'un coup après chaque refresh (`ArcSwap`) : les lectures ne copient jamais. Index `HashMap<id, Item>` et index de recherche floue reconstruits hors du thread principal |
| Avatars des marchands chargés depuis une URL distante au moment d'afficher l'overlay | Toutes les images (marchands, icônes) en cache disque, **décodées en mémoire au démarrage** |

**Champs utilisés** (présents dans le schéma tarkov.dev) : `id name shortName width height types lastLowPrice avg24hPrice low24hPrice changeLast48hPercent lastOfferCount updated sellFor{vendor price currency priceRUB} gridImageLink backgroundColor`.

- **Affichage :** prix flea récent (`lastLowPrice`), moyenne 24 h, tendance 48 h, meilleur marchand (max de `sellFor` hors flea), ₽ par case, frais flea (formule locale), profit net flea vs marchand, badge « non vendable au flea » (`noFlea`).
- **Historique** (`historicalPrices`) : via GraphQL, à la demande seulement (v2).
- La source de données est isolée derrière un trait `PriceSource` : on peut changer de fournisseur sans toucher au reste.

### 4.8 Latence du scan d'inspection : d'où vient celle de RatScanner

**Ce n'est pas un problème de cache API.** Les prix sont déjà en mémoire au moment du scan, aucune requête réseau n'est faite. La latence vient de la chaîne de traitement, tout en synchrone, dans cet ordre (lu dans `RatScannerMain.NameScan`, puis RatEye `Inspection.cs`) :

| # | Étape | Problème | Coût (estimation, non mesuré) |
|---|---|---|---|
| 1 | Déclenchement sur le **relâchement** du clic (KeyUp), via un hook bas niveau | On attend la fin du clic | ~0-100 ms selon le clic |
| 2 | **`Thread.Sleep(50)`** fixe « pour laisser l'UI du jeu se mettre à jour » | Attente aveugle, même quand l'UI est déjà prête | **50 ms garantis** |
| 3 | Capture GDI `CopyFromScreen` | OK sur une petite zone | ~2-10 ms |
| 4 | Recherche de la loupe par template matching (2 orientations) | OK | ~2-10 ms |
| 5 | Titre **agrandi à l'échelle 4K** (×2 en 1080p), seuil fixe 120, puis **Tesseract LSTM** | Tesseract est lent, et le coût grandit avec la largeur de l'image agrandie | **~50-200 ms** |
| 5b | **1er scan de la session** : initialisation paresseuse de Tesseract (chargement du traineddata) | Le premier scan est nettement plus lent | +plusieurs centaines de ms |
| 6 | Appariement : `items.Aggregate(...)` calcule **2 Levenshtein et 2 translittérations par objet**, sur ~4 000 objets, avec allocations à chaque fois | Force brute, ~8 000 distances par scan | ~10-40 ms |
| 7 | `GetItems()` copie le tableau, puis recherche linéaire par id | Gaspillage | <1 ms |
| 8 | Overlay : `Dispatcher.BeginInvoke`, `Show()` de la fenêtre WPF, re-rendu Blazor, IPC vers WebView2, puis layout, paint et composition Chromium | Toute une pile navigateur pour quelques chiffres | **~30-100 ms** |
| 8b | Avatar du marchand chargé depuis une URL distante | « Pop » visible après l'affichage, quand l'image n'est pas dans le cache HTTP | variable |

Ordre de grandeur cumulé : **~150-400 ms**, et bien plus au premier scan. C'est cette « mini latence » qu'on ressent.

**Ce qu'on fait à la place** (budget visé : < 100 ms entre le clic et l'overlay) :
1. Déclenchement sur l'**appui** (Raw Input), pas sur le relâchement.
2. Pas de sleep fixe : **capture répétée toutes les ~8 ms** de la petite zone jusqu'à détecter la fenêtre (timeout ~200 ms). On traite dès que c'est prêt.
3. OCR sur le titre à **sa taille native** (agrandissement seulement si le bench montre que c'est utile), avec un **seuillage adaptatif** (Otsu) plutôt qu'un seuil fixe.
4. **Préchauffage au démarrage** : moteur OCR initialisé, une inférence à blanc, modèle d'icônes chargé en tâche de fond. Le premier scan est aussi rapide que les suivants.
5. Appariement : noms **normalisés une seule fois** au chargement (minuscules, accents retirés, translittération), puis index de trigrammes. On récupère ~20 candidats et on ne calcule Levenshtein que sur eux, ce qui donne quelques microsecondes au lieu de dizaines de ms.
6. Overlay **créé au démarrage et jamais détruit** : on le déplace et on le rend visible, avec un rendu natif sans navigateur. Toutes les images sont déjà décodées en mémoire.
7. **Instrumentation** : chaque étape est chronométrée (`tracing`) et visible dans un overlay de debug activable. On mesure la latence au lieu de la deviner.

### 4.9 Distribution
Exe unique portable, mise à jour automatique via les releases GitHub, icône dans la zone de notification. Signature de code à prévoir (sinon SmartScreen avertit).

---

## 5. Stack retenue (proposition)

```
Rust (édition 2024), workspace :
├─ config/      réglages typés (TOML), valeurs par défaut, validation, rechargement à chaud, autodétection
├─ core/        modèles, normalisation par locale, appariement flou, prix et frais (aucune dépendance Windows → testable)
├─ data/        client json.tarkov.dev (ETag, single-flight, stale-while-revalidate), cache disque, snapshot embarqué
├─ capture/     DXGI Duplication (windows-capture) + repli BitBlt, HDR → sRGB
├─ vision/      OCR (Windows.Media.Ocr via crate `windows`), géométrie grille/infobulle, embeddings (ort)
├─ input/       RegisterHotKey + Raw Input
├─ ui/          egui : carte d'overlay + fenêtre de réglages + icône de notification
└─ bench/       CLI : rejoue un dataset de captures, mesure précision et latence de chaque méthode
tools/ (Python) entraînement et export ONNX du modèle d'embedding, génération des données synthétiques
```

---

## 6. Feuille de route

### Phase 0 : mesurer avant de coder (essentiel)
1. Constituer un **dataset de captures 1.3.5** sur ta config : infobulles, fenêtres d'inspection, stash (haut éclairé, conteneurs, fonds clairs en raid), à ta résolution et, si possible, en 1440p et 4K, et dans **plusieurs langues de jeu** (au moins une latine, le russe et une CJK) pour valider l'OCR multilingue. Mesurer aussi la latence de RatScanner sur les mêmes cas, comme point de comparaison.
2. Écrire le CLI `bench`, comparer **WinOCR vs PaddleOCR** sur infobulles et titres, et mesurer la latence de capture DXGI.
3. Prototype d'icônes : baseline embedding pré-entraîné sans fine-tuning + OCR du nom court, pour voir la précision brute.
4. **Décision chiffrée** sur l'OCR et la méthode d'icônes.

### Phase 1 : MVP « prix au survol »
Données et cache, touche de raccourci, modes infobulle et inspection, carte d'overlay (nom, prix flea récent, moyenne, meilleur marchand, ₽/case), bascule PvP/PvE, icône de notification.

### Phase 2 : scan d'icônes
Détection de la grille, fine-tuning de l'embedding sur données synthétiques, fusion avec l'OCR du nom court, affichage des candidats en cas de doute.

### Phase 3 : finition
Fenêtre de réglages (touches, position et opacité de l'overlay, champs affichés), thème soigné et animations légères, multilingue, mise à jour automatique, historique des prix.

### Plus tard (optionnel)
Besoins quêtes/hideout (intégration TarkovTracker), valeur totale d'une sélection.

---

## 7. Risques

| Risque | Mitigation |
|---|---|
| **Ban** | 100 % externe : capture d'écran uniquement, aucune lecture mémoire, aucune injection ni hook DirectX. Une simple fenêtre topmost, comme RatScanner depuis 5 ans |
| Changement d'UI après un patch | Tout passe par le dataset et le `bench` : on rejoue, on mesure, on recalibre |
| Dépendance à tarkov.dev | Cache plus snapshot ; le client est isolé derrière un trait pour pouvoir changer de source |
| HDR, multi-écrans, DSR, mise à l'échelle Windows | Cas couverts dans le dataset de test dès la phase 0 |

---

## 8. Configuration : tout ce qui varie selon le joueur est un paramètre

Règle d'architecture : **aucune valeur d'environnement n'est codée en dur**. Chaque paramètre a une valeur par défaut raisonnable, est autodétecté quand c'est possible, peut être surchargé dans les réglages, et prend effet **sans redémarrage**.

| Paramètre | Valeurs | Défaut / autodétection | Modules concernés |
|---|---|---|---|
| **Langue du jeu** | Les 16 langues de tarkov.dev | Langue de Windows, ou lue dans la config du jeu si on la trouve de façon fiable | `data` (fichier `items_{lang}`), `vision` (choix du moteur et du modèle OCR selon l'écriture : latin, cyrillique, CJK), `core` (normalisation : accents, translittération) |
| Langue de l'interface | Indépendante de celle du jeu | Langue de Windows | `ui` (i18n via fichiers Fluent) |
| Mode de jeu | PvP (`regular`) / PvE (`pve`) | Bascule manuelle par raccourci, autodétection via les logs du jeu en v2 (RatScanner le fait déjà) | `data` (cache séparé par mode) |
| Résolution, DPI, écran du jeu | — | Autodétectés à partir de la fenêtre du jeu, **recalculés quand elle change** (RatScanner ne le fait pas, cf. #890) | `capture`, `vision` (échelle de l'UI) |
| HDR | — | Autodétecté sur l'écran du jeu | `capture` (conversion FP16 → sRGB) |
| Raccourcis et modes de scan | Survol + touche, inspection, icône ; chacun activable | Les trois modes actifs, avec des touches par défaut | `input` |
| Overlay | Position, opacité, durée d'affichage, champs affichés | Préréglage « compact » | `ui` |
| Rafraîchissement des prix | Intervalle | 5 min | `data` |

Implémentation : un struct `Settings` (serde + TOML) validé au chargement. Chaque module reçoit **seulement la partie qui le concerne** (injection), et s'abonne à ses changements. Exemple : changer la langue recharge le fichier de traduction, change le moteur OCR et reconstruit l'index de recherche, sans redémarrer.

## 9. Décisions produit
- **V1 = prix uniquement** (décidé le 19/12/2026). Pas de quêtes, hideout, cartes ni TarkovTracker. On ne télécharge que `items` et `traders`. Les quêtes et le hideout viendront en v2, en gardant les traits `PriceSource` et les données assez génériques pour les ajouter sans refonte.

## 10. État d'avancement (19/12/2026)

Fait : le socle (étapes 1 à 4), la phase 0 (captures réelles, OCR) et le MVP de la phase 1. 110 tests, clippy sans avertissement.

| Crate / outil | Contenu |
|---|---|
| `ts-core` | modèle, langues (16), normalisation (accents, homoglyphes cyrilliques), index trigrammes + Levenshtein, frais du flea (portage exact de tarkov-api), synthèse des prix |
| `ts-config` | `config.toml` validé, mise en quarantaine d'un fichier corrompu, rechargement à chaud, raccourcis, mode portable |
| `ts-platform` | DPI Per-Monitor V2, écrans + HDR, fenêtre du jeu, **lecture de `Game.ini` / `Graphics.ini`** (langue, mode d'affichage, résolution détectés sans rien demander) |
| `ts-capture` | trait `ScreenCapturer` + GDI (DXGI viendra ensuite) |
| `ts-input` | `RegisterHotKey` sur un thread dédié, aucun hook |
| `ts-data` | cache disque + ETag, *single-flight*, repli hors ligne, snapshot embarqué, service de rafraîchissement avec backoff |
| `ts-collector` | collecte du jeu de données de la phase 0 (PNG + JSON + `manifest.jsonl`) |
| `ts-bench` | `env`, `data`, `search`, `price`, `match-bench`, `snapshot` |

Mesures réelles (3440×1440, Release) :
- Données, 1er lancement : 1,5 s (items 1,05 s). Lancements suivants : catalogue local en **45 ms**, puis revalidation ETag (4 × 304) en 156 ms. Cache : 730 Ko.
- Hors ligne, installation vierge : 5 462 objets disponibles en 52 ms grâce au snapshot (1,5 Mo, anglais, PvP + PvE).
- Recherche floue : 16 à 30 µs par requête. Bruit OCR synthétique de 8 % par caractère : **97 à 98,5 % de bon résultat en top 1**, 99 à 99,7 % en top 3 (en, fr, ru, ja). p99 < 0,4 ms.
- Capture GDI d'une zone d'infobulle (1467×533) en DX12 sans bordure : 30 à 40 ms. Elle fonctionne, mais justifie le passage à DXGI.
- Exécutables : `ts-collector` 1,1 Mo ; `ts-bench` 3,6 Mo avec le snapshot. TLS natif de Windows (SChannel), sans crypto embarquée.

Enseignements :
- Les échecs restants viennent tous d'objets **de même nom à une variante près** (« … Default », couleur entre parenthèses, présets). L'OCR seul ne les distingue pas quand le nom est tronqué. Il faudra départager avec la taille de l'objet (cases) ou l'icône.
- Une requête partielle (« Аптечка Salewa ») favorise les noms courts. À corriger avec un score de recouvrement des mots si les vraies captures le montrent.
- Repli de langue : le catalogue annonce la langue **réellement** chargée, ce qui déclenche le téléchargement de la bonne langue.

### Premières captures réelles (19/12/2026, 3440×1440, anglais)

Observations sur 32 captures faites avec `ts-collector`, qui changent le plan dans le bon sens :
- **Infobulle 1.3.5** : cadre noir pur (0,0,0), liseré gris exact (82,89,90) d'un pixel, nom **complet** en blanc. Elle est ancrée au curseur : +13 px à droite, −65 px au-dessus, 53 px de haut en 1440p, soit ~+10 / −49 / 40 px en 1080p. Le mode survol n'a donc besoin que d'une bande d'environ 600×60 px au-dessus du curseur, sur fond noir uni : le cas idéal pour l'OCR.
- **Fenêtre d'inspection** : barre de titre de couleur exacte (25,27,27), ~20 px de haut en 1080p, avec une loupe, le nom complet et un bouton de fermeture rouge sombre. Plusieurs fenêtres peuvent s'empiler en cascade. Dessous, on trouve la **catégorie** (« Weapon parts & mods > Gear mods > Magazines ») et le **poids**, deux indices pour départager les homonymes.
- **Ultrawide** : l'interface est centrée dans une zone 16:9 (2560 px de large en 1440p). L'échelle = min(l/1920, h/1080) est confirmée.
- Le curseur système n'apparaît pas dans les captures GDI, et le jeu le masque en raid. Cela permet de savoir sans analyse d'image si un menu est ouvert.

`ts-vision` (nouveau) repère ces éléments à partir de leurs couleurs exactes, centralisées dans `UiTheme` pour s'adapter à un futur patch ou au HDR :
- infobulle : 0,1 à 0,6 ms ;
- fenêtres d'inspection : 1 à 9 ms sur un écran entier, en repérant le bouton rouge, ou la loupe quand le bouton est hors champ ;
- sur les 32 captures : 9 infobulles et 25 fenêtres trouvées, aucune fausse détection. Les tests de non-régression utilisent des extraits de ces captures.

Corrigé : quand le curseur était près du haut de l'écran, une capture pouvait déborder sur l'écran voisin. Toutes les captures sont désormais limitées à la fenêtre du jeu.

Collecte automatique (`ts-collector --auto`) : dès que le curseur s'immobilise dans un menu, la zone autour de lui est analysée. Chaque nouvelle infobulle ou fenêtre d'inspection est enregistrée, et l'écran entier au plus toutes les 90 s s'il a changé. Il n'y a ni simulation de touches ni hook. Rien n'est capturé en raid ni hors du jeu.

### OCR : premiers résultats (Windows.Media.Ocr, 34 zones réelles)

`ts-bench ocr` découpe chaque infobulle ou titre détecté, le prépare (niveaux de gris, inversion, marge, agrandissement), le lit, puis cherche le nom dans le catalogue :

| Zone | Réglage | Temps OCR (médiane) | Bon objet |
|---|---|---|---|
| Infobulles (9) | sans agrandissement | ~1,5 ms | 9/9 |
| Titres d'inspection (25) | agrandi ×2 | ~4 ms | 24/25 |

Notes :
- Le PC n'a que le module OCR **français**, qui lit pourtant correctement les noms anglais (alphabet latin).
- La police du jeu barre le zéro, lu « @ ». C'est corrigé par `ts_ocr::clean_text`.
- La seule erreur vient d'un titre coupé par le bord de la capture (« …und magazine »), avec un score bas (0,54) qui sera signalé comme incertain. À traiter : signaler les titres coupés et chercher alors sur la fin du nom.
- Chaîne complète estimée pour le mode survol : capture d'une petite bande, détection (< 1 ms), OCR (1 à 3 ms) et recherche (< 0,1 ms), soit environ **15 ms au total**, à confirmer avec DXGI. L'estimation pour RatScanner était de 150 à 400 ms.

**Décision** : Windows.Media.Ocr pour la V1, avec un module en `auto` qui prend la langue du jeu, sinon les langues de Windows. PaddleOCR (ONNX) reste le plan B pour les langues sans module Windows (cyrillique ou CJK absents), mais il n'est pas nécessaire pour l'alphabet latin. Sa comparaison est reportée : rien ne justifie aujourd'hui d'embarquer ~25 Mo de runtime et de modèles.

### Phase 1 : MVP « prix au survol » (19/12/2026)

L'application `rublens` fonctionne de bout en bout : touche → capture → repérage → OCR → objet → carte de prix.

| Brique | Contenu |
|---|---|
| `ts-scan` | chaîne indépendante de l'interface : zones relatives au curseur (`ScanGeometry`), infobulle puis fenêtre d'inspection (ou l'inverse) avec une seule touche, réutilisation de la capture quand elle couvre les deux zones, choix de la fenêtre au premier plan d'une cascade, titres coupés signalés. Politique de confiance (`MatchPolicy`) : score, écart avec un autre nom, lecture partielle d'un titre coupé ; les homonymes exacts ne sont pas une ambiguïté. Choix du moteur OCR selon la langue du jeu, avec un message clair si le module de langue Windows manque |
| `ts-overlay` | carte en fenêtre *layered* (alpha par pixel), dessinée avec Direct2D/DirectWrite **en rendu logiciel**, transparente aux clics, jamais activée, hors barre des tâches ; placement automatique (au-dessus de l'infobulle, sinon à droite, à gauche, dessous) ; masquage après une durée ou quand le curseur s'éloigne ; icône de notification dessinée à la volée avec son menu, recréée si Explorer redémarre |
| `rublens` | boucle unique sans verrou ; raccourcis enregistrés **seulement quand le jeu est au premier plan** ; réglages relus à chaud (langue, mode, raccourcis, opacité…) ; textes français/anglais ; journal fichier ; instance unique ; `--check` (diagnostic) et `--preview` (rendu hors écran) |

**Choix révisé : pas d'egui pour la carte.** La carte est trop simple pour justifier un moteur d'interface. Surtout, egui/winit rend difficile la garantie qu'afficher la fenêtre ne vole jamais le focus au jeu (`ShowWindow` active la fenêtre par défaut). En Win32 direct, c'est garanti (`WS_EX_NOACTIVATE`, `SWP_NOACTIVATE`), sans dépendance et en quelques centaines de lignes. egui reste envisageable pour la future fenêtre de réglages (phase 3), dans un processus à part si besoin.

Mesures (release, 3440×1440) :
- Rejeu de la chaîne de l'application sur les 32 vraies captures (`ts-bench scan`), avec la position réelle du curseur : 19 lectures, toutes le bon objet, dont 18 sûres. La seule incertaine est un titre réellement coupé (« -RIKE Ballistic helmet… »), quand même bien identifié. Les 13 autres captures ne contiennent ni infobulle ni fenêtre. Médiane : **4,5 ms** hors capture d'écran (infobulle ~2 ms, titre d'inspection 6 à 9 ms).
- Application au repos : **34 Mo** de mémoire privée, 13 threads, 0,1 s de processeur au démarrage puis 0. Le rendu Direct2D logiciel a fait passer la mémoire de 80 à 34 Mo, en n'ouvrant aucun périphérique sur le GPU du jeu.
- Exécutable : 4,0 Mo, données embarquées comprises.
- La carte n'est visible que quelques secondes après un scan. Le reste du temps, aucune fenêtre ne recouvre le jeu, qui garde son mode de présentation optimal.

À valider en jeu : le temps de capture GDI en conditions réelles, qui reste l'étape la plus lente (6 à 40 ms mesurés), et le ressenti du placement de la carte.

Prochaines étapes : capture DXGI ; titres coupés (recapturer la barre sur toute la largeur) ; départage des homonymes par la catégorie et le poids affichés dans la fenêtre d'inspection ; phase 2 (icônes).

### Lecture rapide, scan automatique, panneau, réglages (19/12/2026)

Retours après la première session en jeu : F4 convient, mais il faut un mode automatique et une lecture qui n'attend pas l'infobulle (comme le Shift+clic de RatScanner), utilisable en jeu rapide. Il faut aussi une carte collée à la fenêtre d'inspection, un panneau fixe et une fenêtre de réglages.

| Brique | Contenu |
|---|---|
| `ts-vision::cell` | repère la case d'objet sous le curseur : bordures gris-bleu de la grille, largeur multiple de 63 × échelle. Localise ensuite le nom court en haut à droite (texte blanc à contour noir), en s'arrêtant aux étiquettes colorées posées à sa gauche |
| `ts-scan` | cible `Cell` et scan `Quick` ; `locate` puis `read` séparés, pour que le scan automatique ne relise pas un nom déjà vu (empreinte du rectangle de texte) ; `identify_short` : recherche sur les noms courts, départage par la taille de l'objet en cases, tolérance aux confusions de la police (0/O, 1/I, 5/S) ; `auto::Dwell` : quand lire (immobilité, essais, vérification, abandon), logique pure et testée |
| `ts-input` | raccourcis souris (`Shift+MouseLeft`…) relevés par `GetAsyncKeyState` toutes les 8 ms : ni crochet ni Raw Input, le clic n'est jamais consommé |
| `ts-overlay` | côté de placement réglable, dont « à côté » (le côté le plus libre, aligné en haut) pour la fenêtre d'inspection ; la carte suit l'objet (masquée quand le curseur en sort) ; **panneau fixe** : fenêtre *layered* jamais activée, transparente aux clics une fois verrouillée, déplaçable à la souris sinon (`HTCAPTION`), position enregistrée en fractions de l'écran ; message d'une autre instance (`WM_APP+3`) |
| `rublens --settings` | fenêtre de réglages egui/eframe (rendu OpenGL), **processus à part** lancé depuis l'icône. Elle montre un aperçu en taille réelle, dessiné par le moteur de la carte, et un plan de l'écran où l'on fait glisser le panneau. Elle enregistre automatiquement (validation, écriture atomique) puis prévient l'application, qui applique aussitôt. Instance unique, testée hors écran (`Context::run_ui`) |

Mesures (`ts-bench cells` sur 3 captures réelles d'inventaire, 3440×1440) : 50 cases repérées, 21 noms sûrs, tous corrects. Médiane **4,6 ms** par lecture, hors capture (10 à 16 ms pour 340×340 px). Les échecs sont des cases recouvertes par une infobulle, des conteneurs étiquetés ou des zones vides. En automatique, seules les lectures sûres s'affichent.

L'exécutable passe de 4 à 8,9 Mo (egui), mais l'application en jeu n'initialise jamais egui : sa mémoire ne change pas.

Points à surveiller en jeu : dans Tarkov, Shift+clic déplace aussi l'objet ; la capture a lieu dans les 8 ms qui suivent l'appui, en général avant que le jeu redessine (raccourci réglable sinon). Les étiquettes de conteneur sont parfois lues avec le nom.

### Conseil de vente : flea ou marchand (19/12/2026)

La carte commence par une ligne « Vendre : Flea / <marchand> » avec l'écart. `ts_core::pricing::advise` est une logique pure et testée. Le flea n'est conseillé que si son gain net (taxe déduite) dépasse le meilleur marchand d'au moins `sell.min_gain_percent` % (10 par défaut) et d'au moins `sell.min_gain_rub` ₽ (0 par défaut). Une annonce coûte du temps et un emplacement, et le prix peut baisser. Le prix flea retenu est réglable (`last`, `average`, `lowest`). La taxe reprend la formule de tarkov.dev avec les taux de l'API ; la réduction du centre de renseignement niveau 3 devient un réglage (`fees.intel_center_discount_percent`, 30 par défaut). Raisons distinguées : gain suffisant, sous le pourcentage, sous la somme, marchand plus généreux, interdit au flea, pas de prix flea, pas de marchand.

Sur les prix réels : la taxe inverse parfois la décision. Exemple : la LEDX, 563 333 ₽ au flea, rapporte 478 113 ₽ net, contre 494 700 ₽ chez Therapist.

### Carte stable, mises à jour, dépôts, documentation (19/12/2026)

**Carte stable.** En jeu, la carte se replaçait quand l'infobulle apparaissait après coup. Le scan automatique retient désormais l'objet affiché. Les règles :
- une nouvelle lecture du même objet ne change que son empreinte, sans redessiner ni déplacer la carte ;
- un échec de lecture passager (infobulle qui recouvre le nom) garde la carte 1,2 s ;
- un bouton de souris enfoncé suspend la minuterie sans masquer la carte.

**Mises à jour (`ts-update`).** L'application lit `latest.json` (version, URL, taille, SHA-256, page) sur la dernière release de la vitrine publique, au démarrage puis toutes les 12 h. L'installation se fait sur clic dans le menu de l'icône :
1. téléchargement en HTTPS (64 Mio au plus) ;
2. vérification de la taille, de l'empreinte SHA-256 (CNG de Windows, pas de bibliothèque embarquée) et de l'en-tête `MZ` ;
3. échange de l'exécutable par renommage, avec retour arrière en cas d'échec ;
4. redémarrage avec `--after-update <PID>`, qui attend la fin de l'ancien processus.

Une version préliminaire n'est proposée qu'à qui en utilise déjà une. Si le dossier n'est pas accessible en écriture, la page de la release s'ouvre.

**Nom, dépôt et CI.** L'application s'appelle désormais **Rublens** (rouble + lens), un nom distinctif sans homonyme sur GitHub. Ce changement entraîne :
- exécutable `rublens.exe` ;
- dossiers `%APPDATA%\Rublens` et `%LOCALAPPDATA%\Rublens`, repris au premier lancement depuis l'ancien nom `TarkovScanner` (déplacement, ou copie de la configuration si l'ancienne version tient encore ses fichiers) ;
- classes de fenêtre, mutex et User-Agent renommés.

Les crates internes gardent leur préfixe `ts-`. Le code est publié directement dans un dépôt public, `Fofonew/rublens`, avec ses releases : pas de vitrine séparée. La CI tourne sur les runners Windows de GitHub, gratuits pour un dépôt public. Il n'y a pas de runner auto-hébergé, car une pull request venue d'un fork y exécuterait son code. Licence MIT.

**Images du README.** `rublens --readme-images` produit les images de la fenêtre de réglages sans rien afficher. egui fournit des triangles et des textures ; `snapshot.rs` les rastérise en logiciel, avec le découpage de chaque primitive. Les textures sont gardées d'une image à l'autre, car egui ne renvoie pas l'atlas des polices. Les cartes sont dessinées par leur propre moteur (Direct2D, hors écran).

Ces rendus ont révélé que ↖, ↘ et ⚠ s'affichaient en carré vide dans les réglages. Segoe UI Symbol (police de Windows) sert maintenant de dernier repli. Un test vérifie que chaque symbole écrit dans la fenêtre a un glyphe.

Mesure avec l'application en jeu : 44 Mo de mémoire privée, 75 Mo de working set avec les bibliothèques système partagées. L'exécutable fait 9,1 Mo.

---

Sources : [RatScanner](https://github.com/RatScanner/RatScanner) · [RatEye](https://github.com/RatScanner/RatEye) · [schéma tarkov.dev](https://github.com/the-hideout/tarkov-api) · [Patch 1.3.5.0, GameLeap](https://www.gameleap.com/articles/escape-from-tarkov-1-3-5-0-patch-notes-all-changes) · [Patch 1.3.5.0, patched.gg](https://patched.gg/games/escape-from-tarkov/patch-1350) · [Tauri v2 pour un overlay (DEV)](https://dev.to/manasightgg/why-i-chose-tauri-v2-for-a-desktop-overlay-in-2026-597h) · [Tarkov Bazaar](https://www.overwolf.com/app/chaisoft-tarkov_bazaar)
