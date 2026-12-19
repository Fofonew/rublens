//! Structure complète des réglages.
//!
//! Toutes les sections utilisent `#[serde(default)]` : un fichier partiel, ou
//! écrit par une version plus ancienne, se charge sans erreur, et les champs
//! manquants prennent leur valeur par défaut. Les champs inconnus (fichier
//! écrit par une version plus récente) sont ignorés.

use crate::hotkey::Hotkey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::PathBuf;
use ts_core::{FeeContext, FleaReference, GameMode, Locale, SellRules};

/// Version du schéma de configuration, pour de futures migrations.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub general: GeneralSettings,
    pub data: DataSettings,
    pub fees: FeeSettings,
    pub sell: SellSettings,
    pub scan: ScanSettings,
    pub overlay: OverlaySettings,
    pub update: UpdateSettings,
    pub collector: CollectorSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            schema_version: SCHEMA_VERSION,
            general: GeneralSettings::default(),
            data: DataSettings::default(),
            fees: FeeSettings::default(),
            sell: SellSettings::default(),
            scan: ScanSettings::default(),
            overlay: OverlaySettings::default(),
            update: UpdateSettings::default(),
            collector: CollectorSettings::default(),
        }
    }
}

/// Langue : détectée automatiquement ou forcée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LanguageSetting {
    #[default]
    Auto,
    Fixed(Locale),
}

impl LanguageSetting {
    /// Langue effective : la langue forcée, sinon la langue détectée, sinon l'anglais.
    pub fn resolve(self, detected: Option<Locale>) -> Locale {
        match self {
            LanguageSetting::Fixed(l) => l,
            LanguageSetting::Auto => detected.unwrap_or(Locale::En),
        }
    }
}

impl Serialize for LanguageSetting {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            LanguageSetting::Auto => s.serialize_str("auto"),
            LanguageSetting::Fixed(l) => s.serialize_str(l.code()),
        }
    }
}

impl<'de> Deserialize<'de> for LanguageSetting {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.trim().eq_ignore_ascii_case("auto") {
            return Ok(LanguageSetting::Auto);
        }
        s.parse::<Locale>().map(LanguageSetting::Fixed).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// Langue du jeu : détermine les noms d'objets et le moteur OCR.
    pub game_language: LanguageSetting,
    /// Langue de l'interface de Rublens (indépendante de celle du jeu).
    pub ui_language: LanguageSetting,
    pub game_mode: GameMode,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        GeneralSettings { game_language: LanguageSetting::Auto, ui_language: LanguageSetting::Auto, game_mode: GameMode::Regular }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataSettings {
    /// Racine des dumps JSON (`{base_url}/{regular|pve}/{items|traders…}`).
    pub base_url: String,
    /// Intervalle entre deux vérifications des prix.
    pub refresh_interval_secs: u64,
    pub request_timeout_secs: u64,
}

impl Default for DataSettings {
    fn default() -> Self {
        DataSettings { base_url: "https://json.tarkov.dev".into(), refresh_interval_secs: 300, request_timeout_secs: 30 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeeSettings {
    /// Niveau du centre de renseignement (0 à 3).
    pub intel_center_level: u8,
    /// Niveau de la compétence « Hideout management » (0 à 51).
    pub hideout_management_level: u8,
    /// Réduction de la taxe flea au niveau 3 du centre de renseignement, en %
    /// (30 dans le jeu).
    pub intel_center_discount_percent: u8,
}

impl Default for FeeSettings {
    fn default() -> Self {
        FeeSettings {
            intel_center_level: 0,
            hideout_management_level: 0,
            intel_center_discount_percent: ts_core::pricing::INTEL_CENTER_DISCOUNT_PERCENT,
        }
    }
}

impl From<FeeSettings> for FeeContext {
    fn from(f: FeeSettings) -> Self {
        FeeContext {
            intel_center_level: f.intel_center_level,
            hideout_management_level: f.hideout_management_level,
            intel_center_discount_percent: f.intel_center_discount_percent,
        }
    }
}

/// Adresse par défaut du manifeste des mises à jour (dernière release).
pub const DEFAULT_UPDATE_URL: &str = "https://github.com/Fofonew/rublens/releases/latest/download/latest.json";

/// Mises à jour de l'application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Rechercher les mises à jour au démarrage puis régulièrement (elles ne
    /// sont jamais installées sans le demander).
    pub check: bool,
    pub interval_hours: u64,
    /// Manifeste `latest.json` de la dernière release (HTTPS).
    pub manifest_url: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings { check: true, interval_hours: 12, manifest_url: DEFAULT_UPDATE_URL.into() }
    }
}

/// Conseil de vente : à partir de quand le flea vaut la peine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SellSettings {
    /// Prix flea retenu : `last` (dernier prix bas), `average` (moyenne
    /// 24 h) ou `lowest` (le plus bas des deux, prudent).
    pub flea_reference: FleaReference,
    /// Le flea est conseillé s'il rapporte, taxe déduite, au moins ce
    /// pourcentage de plus que le meilleur marchand…
    pub min_gain_percent: f32,
    /// … et au moins cette somme de plus (0 : pas de minimum).
    pub min_gain_rub: u64,
}

impl Default for SellSettings {
    fn default() -> Self {
        let r = SellRules::default();
        SellSettings { flea_reference: r.reference, min_gain_percent: r.min_gain_percent, min_gain_rub: r.min_gain_rub }
    }
}

/// Un mode de scan et son raccourci.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanBinding {
    pub enabled: bool,
    pub hotkey: Hotkey,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanSettings {
    /// Survol d'un objet + touche : lecture de l'infobulle du jeu (ou, si
    /// elle n'est pas encore affichée, du nom court de l'icône).
    pub hover: ScanBinding,
    /// Lecture immédiate du nom court imprimé sur l'icône, sans attendre
    /// l'infobulle (Shift+clic par défaut, comme RatScanner). Le clic n'est
    /// pas consommé : le jeu le reçoit normalement. Ignoré en raid.
    pub quick: ScanBinding,
    /// Fenêtre d'inspection ouverte + touche : lecture du titre.
    pub inspect: ScanBinding,
    /// Icône sous le curseur + touche : reconnaissance visuelle.
    pub icon: ScanBinding,
    /// Bascule PvP / PvE.
    pub toggle_game_mode: Option<Hotkey>,
    /// N'enregistre les raccourcis que lorsque le jeu est au premier plan :
    /// F4 & co. restent utilisables dans les autres applications.
    pub hotkeys_only_in_game: bool,
    /// Scan automatique au survol (sans touche).
    pub auto: AutoScanSettings,
}

impl Default for ScanSettings {
    fn default() -> Self {
        ScanSettings {
            hover: ScanBinding { enabled: true, hotkey: Hotkey::must("F4") },
            quick: ScanBinding { enabled: true, hotkey: Hotkey::must("Shift+MouseLeft") },
            inspect: ScanBinding { enabled: true, hotkey: Hotkey::must("Shift+F4") },
            icon: ScanBinding { enabled: true, hotkey: Hotkey::must("Ctrl+F4") },
            toggle_game_mode: Some(Hotkey::must("Ctrl+Alt+P")),
            hotkeys_only_in_game: true,
            auto: AutoScanSettings::default(),
        }
    }
}

/// Scan automatique : quand le curseur s'arrête sur un objet dans le jeu, la
/// zone de l'infobulle est lue et la carte s'affiche seule ; elle disparaît
/// avec l'infobulle. Les touches de scan restent utilisables.
///
/// Rien n'est lu si le jeu n'est pas au premier plan, en raid (curseur
/// verrouillé au centre) ou pendant un glisser-déposer. Aucune touche n'est
/// simulée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoScanSettings {
    pub enabled: bool,
    /// Active ou coupe le scan automatique.
    pub toggle: Option<Hotkey>,
    /// Immobilité du curseur avant la première lecture (ms).
    pub rest_ms: u64,
    /// Nouvel essai tant que l'infobulle n'est pas apparue (ms).
    pub retry_ms: u64,
    /// Abandon si aucune infobulle après ce temps d'immobilité (ms).
    pub search_ms: u64,
    /// Vérifie que l'infobulle est toujours là, carte affichée (ms) : la
    /// carte disparaît avec elle, ou change si l'objet sous le curseur change
    /// (molette).
    pub confirm_ms: u64,
    /// Arrêt des vérifications après ce temps sur le même objet (ms).
    pub hold_ms: u64,
    /// Lecture de la position du curseur (ms). Lecture seule, coût négligeable.
    pub poll_ms: u64,
}

impl Default for AutoScanSettings {
    fn default() -> Self {
        AutoScanSettings {
            enabled: false,
            toggle: Some(Hotkey::must("Ctrl+Alt+A")),
            rest_ms: 150,
            retry_ms: 100,
            search_ms: 2500,
            confirm_ms: 400,
            hold_ms: 20_000,
            poll_ms: 40,
        }
    }
}

/// Champs affichés dans la carte d'overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayFields {
    pub flea_recent: bool,
    pub avg24h: bool,
    pub change_48h: bool,
    pub best_trader: bool,
    pub per_slot: bool,
    pub flea_fee: bool,
    /// Conseil : vendre au flea ou au marchand.
    pub advice: bool,
    /// Sous-titre : nom court, taille, mode.
    pub subtitle: bool,
    /// Ancienneté des prix et données hors ligne.
    pub freshness: bool,
}

impl Default for OverlayFields {
    fn default() -> Self {
        OverlayFields {
            flea_recent: true,
            avg24h: true,
            change_48h: true,
            best_trader: true,
            per_slot: true,
            flea_fee: false,
            advice: true,
            subtitle: true,
            freshness: true,
        }
    }
}

/// Où s'affichent les prix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    /// Carte à côté de l'élément lu (infobulle, fenêtre d'inspection).
    #[default]
    Card,
    /// Panneau fixe, placé où l'on veut, mis à jour à chaque scan.
    Panel,
}

/// Côté préféré de la carte par rapport à l'élément lu. Si la carte n'y tient
/// pas, les autres côtés sont essayés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Above,
    Below,
    Left,
    Right,
    /// À gauche ou à droite, du côté où il y a le plus de place, aligné en haut.
    Beside,
}

/// Espacements de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// Panneau fixe (mode [`DisplayMode::Panel`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSettings {
    /// Position dans la fenêtre du jeu, de 0 (gauche/haut) à 1 (droite/bas).
    /// Le bord du panneau le plus proche du bord de l'écran sert de repère :
    /// un panneau calé à droite grandit vers la gauche.
    pub x: f32,
    pub y: f32,
    /// Verrouillé : transparent aux clics. Déverrouillé : se déplace à la
    /// souris.
    pub locked: bool,
}

impl Default for PanelSettings {
    fn default() -> Self {
        PanelSettings { x: 0.985, y: 0.1, locked: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    pub display: DisplayMode,
    /// Opacité du fond (0.2 à 1).
    pub opacity: f32,
    /// Durée d'affichage après un scan.
    pub duration_ms: u64,
    /// Facteur de taille appliqué par-dessus la mise à l'échelle automatique.
    pub scale: f32,
    /// Masque la carte quand le curseur s'éloigne de plus de cette distance
    /// (pixels d'une interface 1080p ; 0 = jamais).
    pub hide_on_move_px: u32,
    /// Durée d'affichage des messages d'échec (rien trouvé, illisible).
    pub error_duration_ms: u64,
    /// Côté préféré pour une infobulle.
    pub tooltip_side: Side,
    /// Côté préféré pour une fenêtre d'inspection.
    pub inspect_side: Side,
    /// Écart entre la carte et l'élément lu (pixels 1080p).
    pub gap_px: u32,
    /// Police (celle du système si elle n'est pas installée).
    pub font_family: String,
    pub density: Density,
    pub fields: OverlayFields,
    pub panel: PanelSettings,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        OverlaySettings {
            display: DisplayMode::Card,
            opacity: 0.94,
            duration_ms: 4000,
            scale: 1.0,
            hide_on_move_px: 180,
            error_duration_ms: 1800,
            tooltip_side: Side::Above,
            inspect_side: Side::Beside,
            gap_px: 6,
            font_family: DEFAULT_FONT.into(),
            density: Density::Comfortable,
            fields: OverlayFields::default(),
            panel: PanelSettings::default(),
        }
    }
}

pub const DEFAULT_FONT: &str = "Segoe UI";

/// Zone capturée, relative au curseur, exprimée en pixels d'une interface
/// 1080p (mise à l'échelle automatiquement selon la résolution du jeu).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionSpec {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureBinding {
    pub hotkey: Hotkey,
    pub region: RegionSpec,
}

/// Outil de collecte de captures (phase 0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectorSettings {
    /// Dossier de sortie ; par défaut `captures` dans le dossier courant.
    pub output_dir: Option<PathBuf>,
    /// Bip sonore de confirmation (utile en plein jeu).
    pub beep: bool,
    pub tooltip: CaptureBinding,
    pub inspect: CaptureBinding,
    pub icon: CaptureBinding,
    pub fullscreen: Hotkey,
    /// Collecte automatique, sans raccourci.
    pub auto: AutoCollectSettings,
}

/// Collecte automatique : le collecteur enregistre seul les infobulles et les
/// fenêtres d'inspection détectées pendant que vous jouez.
///
/// Rien n'est capturé si le jeu n'est pas au premier plan ou si le curseur est
/// masqué (en raid). Aucune touche n'est simulée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoCollectSettings {
    /// Activée par défaut au lancement du collecteur (sinon : option `--auto`).
    pub enabled: bool,
    /// Fréquence de lecture du curseur (ms). Lecture seule, coût négligeable.
    pub poll_ms: u64,
    /// Immobilité du curseur requise avant une capture (ms).
    pub rest_ms: u64,
    /// Nouvelle vérification tant que le curseur reste immobile (ms).
    pub recheck_ms: u64,
    /// Écran entier au plus toutes les N secondes, seulement dans les menus
    /// (une infobulle ou une fenêtre d'inspection vient d'être vue) et si
    /// l'écran a changé. 0 = jamais.
    pub fullscreen_interval_secs: u64,
    /// Arrêt de la collecte automatique au-delà de cette taille de session (Mo).
    pub max_session_mb: u64,
}

impl Default for AutoCollectSettings {
    fn default() -> Self {
        AutoCollectSettings {
            enabled: false,
            poll_ms: 50,
            rest_ms: 450,
            recheck_ms: 1500,
            fullscreen_interval_secs: 90,
            max_session_mb: 2048,
        }
    }
}

impl Default for CollectorSettings {
    fn default() -> Self {
        CollectorSettings {
            output_dir: None,
            beep: true,
            tooltip: CaptureBinding { hotkey: Hotkey::must("F7"), region: RegionSpec { left: -300, top: -200, width: 1100, height: 400 } },
            inspect: CaptureBinding { hotkey: Hotkey::must("F8"), region: RegionSpec { left: -700, top: -300, width: 1400, height: 600 } },
            icon: CaptureBinding { hotkey: Hotkey::must("F9"), region: RegionSpec { left: -300, top: -300, width: 600, height: 600 } },
            fullscreen: Hotkey::must("F10"),
            auto: AutoCollectSettings::default(),
        }
    }
}

impl Settings {
    /// Corrige les valeurs hors bornes et renvoie la liste des corrections,
    /// pour les journaliser. Ne fait jamais échouer le chargement.
    pub fn validate(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        let defaults = Settings::default();

        if self.schema_version > SCHEMA_VERSION {
            warnings.push(format!(
                "configuration écrite par une version plus récente (schéma {}), champs inconnus ignorés",
                self.schema_version
            ));
        }
        self.schema_version = SCHEMA_VERSION;

        let url = self.data.base_url.trim().trim_end_matches('/').to_owned();
        if !url.starts_with("https://") {
            warnings.push(format!("data.base_url « {} » doit être en https, valeur par défaut utilisée", self.data.base_url));
            self.data.base_url = defaults.data.base_url.clone();
        } else {
            self.data.base_url = url;
        }

        clamp_u64(&mut self.data.refresh_interval_secs, 60, 86_400, "data.refresh_interval_secs", &mut warnings);
        clamp_u64(&mut self.data.request_timeout_secs, 5, 300, "data.request_timeout_secs", &mut warnings);
        clamp_u8(&mut self.fees.intel_center_level, 0, 3, "fees.intel_center_level", &mut warnings);
        clamp_u8(&mut self.fees.hideout_management_level, 0, 51, "fees.hideout_management_level", &mut warnings);
        clamp_u8(&mut self.fees.intel_center_discount_percent, 0, 100, "fees.intel_center_discount_percent", &mut warnings);
        clamp_f32(&mut self.sell.min_gain_percent, 0.0, 1000.0, "sell.min_gain_percent", &mut warnings);
        clamp_u64(&mut self.update.interval_hours, 1, 168, "update.interval_hours", &mut warnings);
        let url = self.update.manifest_url.trim().to_owned();
        if !url.starts_with("https://") {
            warnings.push(format!("update.manifest_url « {} » doit être en https, valeur par défaut utilisée", self.update.manifest_url));
            self.update.manifest_url = DEFAULT_UPDATE_URL.into();
        } else {
            self.update.manifest_url = url;
        }
        clamp_u64(&mut self.sell.min_gain_rub, 0, 100_000_000, "sell.min_gain_rub", &mut warnings);
        clamp_f32(&mut self.overlay.opacity, 0.2, 1.0, "overlay.opacity", &mut warnings);
        clamp_f32(&mut self.overlay.scale, 0.5, 3.0, "overlay.scale", &mut warnings);
        clamp_u64(&mut self.overlay.duration_ms, 500, 60_000, "overlay.duration_ms", &mut warnings);
        clamp_u64(&mut self.overlay.error_duration_ms, 300, 10_000, "overlay.error_duration_ms", &mut warnings);
        let hide = self.overlay.hide_on_move_px.min(4000);
        if hide != self.overlay.hide_on_move_px {
            warnings.push(format!("overlay.hide_on_move_px corrigé en {hide}"));
            self.overlay.hide_on_move_px = hide;
        }
        let gap = self.overlay.gap_px.min(200);
        if gap != self.overlay.gap_px {
            warnings.push(format!("overlay.gap_px corrigé en {gap}"));
            self.overlay.gap_px = gap;
        }
        let font = self.overlay.font_family.trim();
        if font.is_empty() || font.chars().count() > 64 {
            warnings.push(format!("overlay.font_family « {} » invalide, « {DEFAULT_FONT} » utilisée", self.overlay.font_family));
            self.overlay.font_family = DEFAULT_FONT.into();
        } else if font.len() != self.overlay.font_family.len() {
            self.overlay.font_family = font.to_owned();
        }
        clamp_f32(&mut self.overlay.panel.x, 0.0, 1.0, "overlay.panel.x", &mut warnings);
        clamp_f32(&mut self.overlay.panel.y, 0.0, 1.0, "overlay.panel.y", &mut warnings);

        let a = &mut self.scan.auto;
        clamp_u64(&mut a.poll_ms, 10, 500, "scan.auto.poll_ms", &mut warnings);
        clamp_u64(&mut a.rest_ms, 0, 5000, "scan.auto.rest_ms", &mut warnings);
        clamp_u64(&mut a.retry_ms, 30, 2000, "scan.auto.retry_ms", &mut warnings);
        clamp_u64(&mut a.search_ms, 200, 30_000, "scan.auto.search_ms", &mut warnings);
        clamp_u64(&mut a.confirm_ms, 100, 5000, "scan.auto.confirm_ms", &mut warnings);
        clamp_u64(&mut a.hold_ms, 1000, 600_000, "scan.auto.hold_ms", &mut warnings);

        for (name, binding) in [
            ("collector.tooltip", &mut self.collector.tooltip),
            ("collector.inspect", &mut self.collector.inspect),
            ("collector.icon", &mut self.collector.icon),
        ] {
            let r = &mut binding.region;
            let (w, h) = (r.width, r.height);
            r.width = w.clamp(16, 8000);
            r.height = h.clamp(16, 8000);
            if (w, h) != (r.width, r.height) {
                warnings.push(format!("{name}.region corrigée en {}x{}", r.width, r.height));
            }
        }

        let auto = &mut self.collector.auto;
        clamp_u64(&mut auto.poll_ms, 10, 1000, "collector.auto.poll_ms", &mut warnings);
        clamp_u64(&mut auto.rest_ms, 100, 10_000, "collector.auto.rest_ms", &mut warnings);
        clamp_u64(&mut auto.recheck_ms, 250, 60_000, "collector.auto.recheck_ms", &mut warnings);
        if auto.fullscreen_interval_secs != 0 {
            clamp_u64(&mut auto.fullscreen_interval_secs, 10, 86_400, "collector.auto.fullscreen_interval_secs", &mut warnings);
        }
        clamp_u64(&mut auto.max_session_mb, 10, 1_000_000, "collector.auto.max_session_mb", &mut warnings);

        warnings.extend(self.duplicate_hotkeys().into_iter().map(|(a, b, hk)| format!("raccourci {hk} utilisé à la fois par {a} et {b}")));
        warnings
    }

    /// Paires de réglages actifs qui utilisent le même raccourci (au sein d'un
    /// même outil).
    pub fn duplicate_hotkeys(&self) -> Vec<(&'static str, &'static str, Hotkey)> {
        let scan: Vec<(&'static str, Hotkey)> = [
            ("scan.hover", self.scan.hover.enabled.then_some(self.scan.hover.hotkey)),
            ("scan.quick", self.scan.quick.enabled.then_some(self.scan.quick.hotkey)),
            ("scan.inspect", self.scan.inspect.enabled.then_some(self.scan.inspect.hotkey)),
            ("scan.icon", self.scan.icon.enabled.then_some(self.scan.icon.hotkey)),
            ("scan.toggle_game_mode", self.scan.toggle_game_mode),
            ("scan.auto.toggle", self.scan.auto.toggle),
        ]
        .into_iter()
        .filter_map(|(n, h)| h.map(|h| (n, h)))
        .collect();
        let collector: Vec<(&'static str, Hotkey)> = vec![
            ("collector.tooltip", self.collector.tooltip.hotkey),
            ("collector.inspect", self.collector.inspect.hotkey),
            ("collector.icon", self.collector.icon.hotkey),
            ("collector.fullscreen", self.collector.fullscreen),
        ];
        let mut dups = Vec::new();
        for group in [scan, collector] {
            for i in 0..group.len() {
                for j in i + 1..group.len() {
                    if group[i].1 == group[j].1 {
                        dups.push((group[i].0, group[j].0, group[i].1));
                    }
                }
            }
        }
        dups
    }

    pub fn fee_context(&self) -> FeeContext {
        self.fees.into()
    }

    /// Frais et seuils du conseil de vente.
    pub fn sell_rules(&self) -> SellRules {
        SellRules {
            fees: self.fee_context(),
            reference: self.sell.flea_reference,
            min_gain_percent: self.sell.min_gain_percent,
            min_gain_rub: self.sell.min_gain_rub,
        }
    }
}

fn clamp_u64(v: &mut u64, min: u64, max: u64, name: &str, w: &mut Vec<String>) {
    let c = (*v).clamp(min, max);
    if c != *v {
        w.push(format!("{name} = {} hors bornes [{min}, {max}], corrigé en {c}", *v));
        *v = c;
    }
}

fn clamp_u8(v: &mut u8, min: u8, max: u8, name: &str, w: &mut Vec<String>) {
    let c = (*v).clamp(min, max);
    if c != *v {
        w.push(format!("{name} = {} hors bornes [{min}, {max}], corrigé en {c}", *v));
        *v = c;
    }
}

fn clamp_f32(v: &mut f32, min: f32, max: f32, name: &str, w: &mut Vec<String>) {
    let c = if v.is_finite() { v.clamp(min, max) } else { max };
    if c != *v {
        w.push(format!("{name} = {} hors bornes [{min}, {max}], corrigé en {c}", *v));
        *v = c;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let s = Settings::default();
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn partial_file_uses_defaults() {
        let s: Settings = toml::from_str(
            r#"
            [general]
            game_language = "fr"
            game_mode = "pve"
            [fees]
            intel_center_level = 3
            "#,
        )
        .unwrap();
        assert_eq!(s.general.game_language, LanguageSetting::Fixed(Locale::Fr));
        assert_eq!(s.general.game_mode, GameMode::Pve);
        assert_eq!(s.fees.intel_center_level, 3);
        assert_eq!(s.data, DataSettings::default());
        assert_eq!(s.scan, ScanSettings::default());
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let s: Settings = toml::from_str("future_section = 1\n[general]\nnew_thing = true\n").unwrap();
        assert_eq!(s.general, GeneralSettings::default());
    }

    #[test]
    fn invalid_language_is_an_error() {
        assert!(toml::from_str::<Settings>("[general]\ngame_language = \"klingon\"\n").is_err());
    }

    #[test]
    fn validation_clamps_and_reports() {
        let mut s = Settings::default();
        s.data.refresh_interval_secs = 1;
        s.data.base_url = "http://insecure".into();
        s.overlay.opacity = 7.0;
        s.fees.intel_center_level = 9;
        let w = s.validate();
        assert_eq!(s.data.refresh_interval_secs, 60);
        assert_eq!(s.data.base_url, "https://json.tarkov.dev");
        assert_eq!(s.overlay.opacity, 1.0);
        assert_eq!(s.fees.intel_center_level, 3);
        assert_eq!(w.len(), 4, "{w:?}");
        // Une configuration valide ne produit aucun avertissement.
        assert!(Settings::default().validate().is_empty());
    }

    #[test]
    fn duplicate_hotkeys_are_detected() {
        let mut s = Settings::default();
        s.scan.icon.hotkey = s.scan.hover.hotkey;
        assert_eq!(s.duplicate_hotkeys().len(), 1);
        s.scan.icon.enabled = false;
        assert!(s.duplicate_hotkeys().is_empty());
    }

    #[test]
    fn display_settings_in_toml() {
        let s: Settings = toml::from_str(
            r#"
            [overlay]
            display = "panel"
            tooltip_side = "right"
            inspect_side = "beside"
            density = "compact"
            font_family = "  Bahnschrift "
            [overlay.panel]
            x = 1.7
            locked = false
            [scan.auto]
            enabled = true
            rest_ms = 99999
            "#,
        )
        .unwrap();
        assert_eq!(s.overlay.display, DisplayMode::Panel);
        assert_eq!(s.overlay.tooltip_side, Side::Right);
        assert_eq!(s.overlay.density, Density::Compact);
        assert!(!s.overlay.panel.locked);
        assert!(s.scan.auto.enabled);
        let mut s = s;
        let w = s.validate();
        assert_eq!(s.overlay.font_family, "Bahnschrift");
        assert_eq!(s.overlay.panel.x, 1.0);
        assert_eq!(s.scan.auto.rest_ms, 5000);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(toml::from_str::<Settings>("[overlay]\ntooltip_side = \"diagonal\"\n").is_err());
    }

    #[test]
    fn sell_settings_in_toml() {
        let s: Settings = toml::from_str(
            r#"
            [fees]
            intel_center_level = 3
            [sell]
            flea_reference = "lowest"
            min_gain_percent = 25
            min_gain_rub = 5000
            "#,
        )
        .unwrap();
        let r = s.sell_rules();
        assert_eq!(r.reference, FleaReference::Lowest);
        assert_eq!(r.min_gain_percent, 25.0);
        assert_eq!(r.min_gain_rub, 5000);
        assert_eq!(r.fees.intel_center_level, 3);
        assert_eq!(r.fees.intel_center_discount_percent, 30, "valeur du jeu par défaut");
        assert!(s.overlay.fields.advice);

        let mut bad = s.clone();
        bad.sell.min_gain_percent = f32::NAN;
        bad.fees.intel_center_discount_percent = 250;
        assert_eq!(bad.validate().len(), 2);
        assert_eq!(bad.fees.intel_center_discount_percent, 100);
    }

    #[test]
    fn update_url_must_be_https() {
        let mut s = Settings::default();
        assert!(s.update.check);
        s.update.manifest_url = "http://example.com/latest.json".into();
        s.update.interval_hours = 0;
        let w = s.validate();
        assert_eq!(w.len(), 2, "{w:?}");
        assert_eq!(s.update.manifest_url, DEFAULT_UPDATE_URL);
        assert_eq!(s.update.interval_hours, 1);
    }

    #[test]
    fn empty_font_falls_back() {
        let mut s = Settings::default();
        s.overlay.font_family = "   ".into();
        assert_eq!(s.validate().len(), 1);
        assert_eq!(s.overlay.font_family, DEFAULT_FONT);
    }

    #[test]
    fn language_resolution() {
        assert_eq!(LanguageSetting::Auto.resolve(Some(Locale::Fr)), Locale::Fr);
        assert_eq!(LanguageSetting::Auto.resolve(None), Locale::En);
        assert_eq!(LanguageSetting::Fixed(Locale::Ru).resolve(Some(Locale::Fr)), Locale::Ru);
    }
}
