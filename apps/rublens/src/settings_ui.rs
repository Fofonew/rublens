//! Fenêtre de réglages : `rublens --settings`, ouverte depuis l'icône
//! de notification.
//!
//! Processus à part : l'interface (egui, rendu OpenGL) n'existe que le temps
//! des réglages, l'application qui tourne en jeu reste légère. Chaque
//! modification est enregistrée dans `config.toml` (validée, écriture
//! atomique) puis signalée à l'application, qui l'applique aussitôt. Un aperçu
//! de la carte, dessiné par le même moteur que l'overlay, suit les réglages.

use crate::app::{style, to_side};
use crate::cards;
use crate::labels;
use anyhow::{Result, anyhow};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant, SystemTime};
use ts_config::{AppPaths, ConfigStore, Density, DisplayMode, Hotkey, LanguageSetting, Settings, Side};
use ts_core::{FleaReference, GameMode, Locale};
use ts_overlay::external;
use ts_platform::Rect;

const TITLE: &str = "Réglages · Rublens";
/// Délai entre la dernière modification et l'enregistrement.
const SAVE_DELAY: Duration = Duration::from_millis(250);
const FILE_POLL: Duration = Duration::from_secs(1);
const GOLD: Color32 = Color32::from_rgb(0xE2, 0xBC, 0x62);

pub fn run(paths: AppPaths) -> Result<()> {
    let Some(_instance) = ts_platform::system::single_instance("RublensSettings") else {
        ts_platform::system::focus_window(TITLE);
        return Ok(());
    };
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default().with_title(TITLE).with_inner_size([1060.0, 720.0]).with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(visuals());
            cc.egui_ctx.set_fonts(fonts());
            Ok(Box::new(SettingsApp::new(store, paths, true)))
        }),
    )
    .map_err(|e| anyhow!("fenêtre de réglages : {e}"))
}

/// Polices système ajoutées à celles d'egui :
/// - Segoe UI en tête (celle de la carte), pour le symbole du rouble (₽) ;
/// - Segoe UI Symbol en dernier repli, pour les flèches et pictogrammes
///   (↖, ⚠…) qu'aucune autre n'a.
///
/// Une police absente est signalée et ignorée : egui garde les siennes.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from).join("Fonts");
    for (file, name, first) in [("segoeui.ttf", "segoe-ui", true), ("seguisym.ttf", "segoe-ui-symbol", false)] {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                let proportional = fonts.families.entry(egui::FontFamily::Proportional).or_default();
                if first {
                    proportional.insert(0, name.to_owned());
                } else {
                    proportional.push(name.to_owned());
                }
                fonts.families.entry(egui::FontFamily::Monospace).or_default().push(name.to_owned());
            }
            Err(e) => tracing::warn!("police {file} introuvable ({e}) : certains symboles s'afficheront en carré"),
        }
    }
    fonts
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.selection.bg_fill = Color32::from_rgb(0x6B, 0x5A, 0x2E);
    v.selection.stroke = Stroke::new(1.0, GOLD);
    v.hyperlink_color = GOLD;
    v.panel_fill = Color32::from_rgb(0x16, 0x18, 0x19);
    v.window_fill = Color32::from_rgb(0x16, 0x18, 0x19);
    v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Scan,
    Display,
    Look,
    Content,
    General,
}

/// Raccourci en cours de saisie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Hover,
    Quick,
    Inspect,
    ToggleMode,
    ToggleAuto,
}

struct SettingsApp {
    store: ConfigStore,
    paths: AppPaths,
    saved: Settings,
    edit: Settings,
    changed_at: Option<Instant>,
    file_mtime: Option<SystemTime>,
    file_checked: Instant,
    tab: Tab,
    capture: Option<Slot>,
    capture_error: Option<String>,
    status: Option<(String, Instant)>,
    confirm_reset: bool,
    /// Échelle d'UI du jeu (résolution lue dans ses réglages).
    game_scale: f32,
    game_size: (u32, u32),
    preview: Option<(egui::TextureHandle, (u32, u32))>,
    preview_of: Option<Settings>,
    /// Prévenir l'application qui tourne (désactivé dans les tests).
    notify: bool,
}

impl SettingsApp {
    fn new(store: ConfigStore, paths: AppPaths, notify: bool) -> Self {
        let saved = (*store.get()).clone();
        let res = ts_platform::game_settings::read().resolution.unwrap_or((2560, 1440));
        SettingsApp {
            file_mtime: mtime(&paths.config_file),
            store,
            paths,
            edit: saved.clone(),
            saved,
            changed_at: None,
            file_checked: Instant::now(),
            tab: Tab::Scan,
            capture: None,
            capture_error: None,
            status: None,
            confirm_reset: false,
            game_scale: ts_platform::game::ui_scale_for(res.0, res.1),
            game_size: res,
            preview: None,
            preview_of: None,
            notify,
        }
    }

    fn fr(&self) -> bool {
        self.edit.general.ui_language.resolve(ts_platform::system::user_locale()) == Locale::Fr
    }

    /// Texte français ou anglais selon la langue de l'interface.
    fn t(&self, fr: &'static str, en: &'static str) -> &'static str {
        if self.fr() { fr } else { en }
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    /// Enregistre après un court délai sans modification, puis prévient
    /// l'application qui tourne.
    fn autosave(&mut self, ctx: &egui::Context) {
        if self.edit != self.saved {
            let at = *self.changed_at.get_or_insert_with(Instant::now);
            if at.elapsed() < SAVE_DELAY {
                ctx.request_repaint_after(SAVE_DELAY);
                return;
            }
            self.save_now();
        }
        self.changed_at = None;
        // Fichier modifié ailleurs (application, éditeur) : on le relit si rien
        // n'est en cours ici.
        if self.file_checked.elapsed() >= FILE_POLL {
            self.file_checked = Instant::now();
            let m = mtime(&self.paths.config_file);
            if m != self.file_mtime {
                self.file_mtime = m;
                if let Ok(s) = self.store.reload() {
                    self.saved = (*s).clone();
                    self.edit = self.saved.clone();
                }
            }
        }
        ctx.request_repaint_after(FILE_POLL);
    }

    fn save_now(&mut self) {
        let edit = self.edit.clone();
        match self.store.update(move |s| *s = edit) {
            Ok(s) => {
                self.saved = (*s).clone();
                // Valeurs corrigées par la validation : on les reprend.
                self.edit = self.saved.clone();
                self.file_mtime = mtime(&self.paths.config_file);
                let running = self.notify && ts_overlay::notify_running(external::CONFIG_CHANGED);
                let msg = if running {
                    self.t("Enregistré et appliqué", "Saved and applied")
                } else {
                    self.t(
                        "Enregistré (Rublens n'est pas lancé : appliqué au prochain démarrage)",
                        "Saved (Rublens is not running: applied on next start)",
                    )
                };
                self.say(msg);
            }
            Err(e) => self.say(format!("{} : {e}", self.t("Échec de l'enregistrement", "Save failed"))),
        }
        self.changed_at = None;
    }

    fn handle_capture(&mut self, ui: &egui::Ui) {
        let Some(slot) = self.capture else { return };
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            let (text, mouse) = match ev {
                egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } => {
                    self.capture = None;
                    self.capture_error = None;
                    return;
                }
                egui::Event::Key { key, pressed: true, modifiers, .. } => match key_name(key) {
                    Some(name) => (format!("{}{name}", mods(modifiers)), false),
                    None => continue,
                },
                egui::Event::PointerButton { button, pressed: true, modifiers, .. } => {
                    let name = match button {
                        egui::PointerButton::Primary => "MouseLeft",
                        egui::PointerButton::Secondary => "MouseRight",
                        egui::PointerButton::Middle => "MouseMiddle",
                        egui::PointerButton::Extra1 => "MouseX1",
                        egui::PointerButton::Extra2 => "MouseX2",
                    };
                    (format!("{}{name}", mods(modifiers)), true)
                }
                _ => continue,
            };
            let Ok(hk) = text.parse::<Hotkey>() else { continue };
            // Un clic gauche ou droit seul déclencherait un scan à chaque clic.
            if mouse && hk.modifiers.is_empty() && matches!(hk.key.vk(), 0x01 | 0x02) {
                self.capture_error = Some(
                    self.t(
                        "Un clic seul n'est pas permis : ajoutez Shift, Ctrl ou Alt.",
                        "A plain click is not allowed: add Shift, Ctrl or Alt.",
                    )
                    .into(),
                );
                continue;
            }
            let s = &mut self.edit.scan;
            match slot {
                Slot::Hover => s.hover.hotkey = hk,
                Slot::Quick => s.quick.hotkey = hk,
                Slot::Inspect => s.inspect.hotkey = hk,
                Slot::ToggleMode => s.toggle_game_mode = Some(hk),
                Slot::ToggleAuto => s.auto.toggle = Some(hk),
            }
            self.capture = None;
            self.capture_error = None;
            return;
        }
    }

    /// Bouton de raccourci : cliquer, puis appuyer sur la combinaison voulue.
    fn hotkey_button(&mut self, ui: &mut egui::Ui, slot: Slot, current: Option<Hotkey>) {
        let l = labels::for_locale(if self.fr() { Locale::Fr } else { Locale::En });
        let waiting = self.capture == Some(slot);
        let text = if waiting {
            RichText::new(self.t("Appuyez sur une touche… (Échap : annuler)", "Press a key… (Esc: cancel)")).color(GOLD)
        } else {
            RichText::new(current.map_or_else(|| self.t("aucun", "none").to_owned(), |h| l.key(&h))).strong()
        };
        // Sens « clic » seulement : la saisie lit les clics suivants.
        if ui.add(egui::Button::new(text).min_size(Vec2::new(170.0, 0.0))).clicked() && !waiting {
            self.capture = Some(slot);
            self.capture_error = None;
        }
    }

    fn tab_scan(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("Lecture rapide (nom court de l'icône)", "Quick read (short name on the icon)"));
        hint(ui, self.t(
            "Lit tout de suite le nom imprimé en haut à droite de l'icône, sans attendre l'infobulle. Le clic n'est pas consommé : le jeu le reçoit normalement. Ignoré en raid.",
            "Reads the name printed at the top right of the icon right away, without waiting for the tooltip. The click is not consumed. Ignored in raid.",
        ));
        egui::Grid::new("quick").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            let label = self.t("Activée", "Enabled");
            ui.checkbox(&mut self.edit.scan.quick.enabled, label);
            let hk = self.edit.scan.quick.hotkey;
            self.hotkey_button(ui, Slot::Quick, Some(hk));
            ui.end_row();
        });

        section(ui, self.t("Scan automatique au survol", "Automatic scan on hover"));
        hint(ui, self.t(
            "Quand le curseur s'arrête sur un objet, la carte s'affiche seule et disparaît quand vous le quittez. Seules les lectures sûres sont affichées.",
            "When the cursor rests on an item, the card shows up by itself and goes away when you leave it. Only confident reads are shown.",
        ));
        egui::Grid::new("auto").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            let label = self.t("Activé", "Enabled");
            ui.checkbox(&mut self.edit.scan.auto.enabled, label);
            ui.label("");
            ui.end_row();
            ui.label(self.t("Délai avant lecture", "Delay before reading"));
            ui.add(egui::Slider::new(&mut self.edit.scan.auto.rest_ms, 0..=1000).suffix(" ms"));
            ui.end_row();
            ui.label(self.t("Activer / couper", "Toggle"));
            ui.horizontal(|ui| {
                let hk = self.edit.scan.auto.toggle;
                self.hotkey_button(ui, Slot::ToggleAuto, hk);
                if hk.is_some() && ui.small_button("×").on_hover_text(self.t("Aucun raccourci", "No shortcut")).clicked() {
                    self.edit.scan.auto.toggle = None;
                }
            });
            ui.end_row();
        });

        section(ui, self.t("Touches", "Keys"));
        egui::Grid::new("keys").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            let label = self.t("Objet survolé (infobulle)", "Hovered item (tooltip)");
            ui.checkbox(&mut self.edit.scan.hover.enabled, label);
            let hk = self.edit.scan.hover.hotkey;
            self.hotkey_button(ui, Slot::Hover, Some(hk));
            ui.end_row();
            let label = self.t("Fenêtre d'inspection", "Inspect window");
            ui.checkbox(&mut self.edit.scan.inspect.enabled, label);
            let hk = self.edit.scan.inspect.hotkey;
            self.hotkey_button(ui, Slot::Inspect, Some(hk));
            ui.end_row();
            ui.label(self.t("Basculer PvP / PvE", "Switch PvP / PvE"));
            ui.horizontal(|ui| {
                let hk = self.edit.scan.toggle_game_mode;
                self.hotkey_button(ui, Slot::ToggleMode, hk);
                if hk.is_some() && ui.small_button("×").clicked() {
                    self.edit.scan.toggle_game_mode = None;
                }
            });
            ui.end_row();
        });
        if let Some(e) = &self.capture_error {
            ui.colored_label(Color32::from_rgb(0xE2, 0x7C, 0x6C), e);
        }
        ui.add_space(6.0);
        let label =
            self.t("Touches actives seulement quand le jeu est au premier plan", "Keys active only while the game is in the foreground");
        ui.checkbox(&mut self.edit.scan.hotkeys_only_in_game, label);
        let dups = self.edit.duplicate_hotkeys();
        for (a, b, hk) in dups {
            ui.colored_label(Color32::from_rgb(0xE6, 0xA0, 0x4A), format!("⚠ {hk} : {a} / {b}"));
        }
    }

    fn tab_display(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("Où afficher les prix", "Where to show prices"));
        let label = self.t("Carte à côté de l'objet", "Card next to the item");
        ui.radio_value(&mut self.edit.overlay.display, DisplayMode::Card, label);
        let label = self.t("Panneau fixe, placé où vous voulez (comme RatScanner)", "Fixed panel, placed where you want (like RatScanner)");
        ui.radio_value(&mut self.edit.overlay.display, DisplayMode::Panel, label);

        if self.edit.overlay.display == DisplayMode::Card {
            section(ui, self.t("Carte", "Card"));
            egui::Grid::new("card").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
                ui.label(self.t("Côté, objet ou infobulle", "Side, item or tooltip"));
                self.side_combo(ui, "tooltip_side", true);
                ui.end_row();
                ui.label(self.t("Côté, fenêtre d'inspection", "Side, inspect window"));
                self.side_combo(ui, "inspect_side", false);
                ui.end_row();
                ui.label(self.t("Écart", "Gap"));
                ui.add(egui::Slider::new(&mut self.edit.overlay.gap_px, 0..=40).suffix(" px"));
                ui.end_row();
                ui.label(self.t("Durée d'affichage", "Display time"));
                let mut secs = self.edit.overlay.duration_ms as f32 / 1000.0;
                if ui.add(egui::Slider::new(&mut secs, 0.5..=20.0).suffix(" s").fixed_decimals(1)).changed() {
                    self.edit.overlay.duration_ms = (secs * 1000.0).round() as u64;
                }
                ui.end_row();
                ui.label(self.t("Masquer si le curseur s'éloigne de", "Hide when the cursor moves away by"));
                ui.add(egui::Slider::new(&mut self.edit.overlay.hide_on_move_px, 0..=600).suffix(" px"))
                    .on_hover_text(self.t("Pixels d'un écran 1080p ; 0 = jamais", "1080p pixels; 0 = never"));
                ui.end_row();
            });
        } else {
            section(ui, self.t("Panneau", "Panel"));
            hint(ui, self.t(
                "Déplacez le panneau dans l'aperçu à droite, ou en jeu une fois déverrouillé (glisser-déposer). Verrouillé, il laisse passer les clics.",
                "Move the panel in the preview on the right, or in game once unlocked (drag and drop). When locked, clicks go through it.",
            ));
            ui.horizontal(|ui| {
                let mut unlocked = !self.edit.overlay.panel.locked;
                if ui.checkbox(&mut unlocked, self.t("Déplaçable à la souris en jeu", "Movable with the mouse in game")).changed() {
                    self.edit.overlay.panel.locked = !unlocked;
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(self.t("Coin :", "Corner:"));
                for (label, x, y) in [("↖", 0.015, 0.02), ("↗", 0.985, 0.02), ("↙", 0.015, 0.98), ("↘", 0.985, 0.98), ("→", 0.985, 0.5)]
                {
                    if ui.button(label).clicked() {
                        self.edit.overlay.panel.x = x;
                        self.edit.overlay.panel.y = y;
                    }
                }
            });
            egui::Grid::new("panel").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
                ui.label(self.t("Horizontal", "Horizontal"));
                pct_slider(ui, &mut self.edit.overlay.panel.x);
                ui.end_row();
                ui.label(self.t("Vertical", "Vertical"));
                pct_slider(ui, &mut self.edit.overlay.panel.y);
                ui.end_row();
            });
        }
        section(ui, self.t("Messages", "Messages"));
        egui::Grid::new("msg").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            ui.label(self.t("Durée des messages d'échec", "Failure message time"));
            let mut secs = self.edit.overlay.error_duration_ms as f32 / 1000.0;
            if ui.add(egui::Slider::new(&mut secs, 0.3..=10.0).suffix(" s").fixed_decimals(1)).changed() {
                self.edit.overlay.error_duration_ms = (secs * 1000.0).round() as u64;
            }
            ui.end_row();
        });
    }

    fn side_combo(&mut self, ui: &mut egui::Ui, id: &str, tooltip: bool) {
        let names = [
            (Side::Above, self.t("Au-dessus", "Above")),
            (Side::Below, self.t("En dessous", "Below")),
            (Side::Left, self.t("À gauche", "Left")),
            (Side::Right, self.t("À droite", "Right")),
            (Side::Beside, self.t("À gauche ou à droite (le plus de place), en haut", "Left or right (most room), at the top")),
        ];
        let value = if tooltip { &mut self.edit.overlay.tooltip_side } else { &mut self.edit.overlay.inspect_side };
        let current = names.iter().find(|(s, _)| s == value).map_or("", |(_, n)| *n);
        egui::ComboBox::from_id_salt(id).width(300.0).selected_text(current).show_ui(ui, |ui| {
            for (s, n) in names {
                ui.selectable_value(value, s, n);
            }
        });
    }

    fn tab_look(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("Taille et lisibilité", "Size and readability"));
        egui::Grid::new("look").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            ui.label(self.t("Taille", "Size"));
            let mut pct = (self.edit.overlay.scale * 100.0).round() as u32;
            if ui
                .add(egui::Slider::new(&mut pct, 50..=300).suffix(" %"))
                .on_hover_text(self.t("Par-dessus l'échelle de l'interface du jeu", "On top of the game UI scale"))
                .changed()
            {
                self.edit.overlay.scale = pct as f32 / 100.0;
            }
            ui.end_row();
            ui.label(self.t("Opacité du fond", "Background opacity"));
            let mut pct = (self.edit.overlay.opacity * 100.0).round() as u32;
            if ui.add(egui::Slider::new(&mut pct, 20..=100).suffix(" %")).changed() {
                self.edit.overlay.opacity = pct as f32 / 100.0;
            }
            ui.end_row();
            ui.label(self.t("Espacement", "Spacing"));
            ui.horizontal(|ui| {
                let label = self.t("Confortable", "Comfortable");
                ui.radio_value(&mut self.edit.overlay.density, Density::Comfortable, label);
                let label = self.t("Compact", "Compact");
                ui.radio_value(&mut self.edit.overlay.density, Density::Compact, label);
            });
            ui.end_row();
            ui.label(self.t("Police", "Font"));
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("font").selected_text(self.edit.overlay.font_family.clone()).show_ui(ui, |ui| {
                    for f in ["Segoe UI", "Segoe UI Semibold", "Bahnschrift", "Arial", "Verdana", "Tahoma", "Consolas"] {
                        ui.selectable_value(&mut self.edit.overlay.font_family, f.to_owned(), f);
                    }
                });
                ui.add(egui::TextEdit::singleline(&mut self.edit.overlay.font_family).desired_width(150.0));
            });
            ui.end_row();
        });
    }

    fn tab_content(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("Lignes affichées", "Rows shown"));
        let fr = self.fr();
        let t = |a: &'static str, b: &'static str| if fr { a } else { b };
        let f = &mut self.edit.overlay.fields;
        ui.checkbox(&mut f.advice, t("Conseil : vendre au flea ou au marchand", "Advice: sell on the flea or to a trader"));
        ui.checkbox(&mut f.flea_recent, t("Prix flea récent", "Recent flea price"));
        ui.checkbox(&mut f.avg24h, t("Moyenne 24 h", "24 h average"));
        ui.checkbox(&mut f.change_48h, t("Tendance sur 48 h", "48 h trend"));
        ui.checkbox(&mut f.best_trader, t("Meilleur marchand", "Best trader"));
        ui.checkbox(&mut f.per_slot, t("Prix par case", "Price per slot"));
        ui.checkbox(&mut f.flea_fee, t("Frais de vente au flea", "Flea listing fee"));
        ui.checkbox(&mut f.subtitle, t("Sous-titre (nom court, taille, mode)", "Subtitle (short name, size, mode)"));
        ui.checkbox(&mut f.freshness, t("Ancienneté des prix", "Price age"));

        section(ui, t("Flea ou marchand ?", "Flea or trader?"));
        hint(
            ui,
            t(
                "Le flea est conseillé quand, taxe déduite, il rapporte au moins ce pourcentage (et cette somme) de plus que le meilleur marchand. Sinon, la carte conseille le marchand et indique l'écart.",
                "The flea is advised when, after the fee, it pays at least this percentage (and this amount) more than the best trader. Otherwise the card advises the trader and shows the gap.",
            ),
        );
        egui::Grid::new("sell").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            ui.label(t("Flea plus cher d'au moins", "Flea pays at least"));
            let mut pct = self.edit.sell.min_gain_percent.round() as u32;
            if ui.add(egui::Slider::new(&mut pct, 0..=100).suffix(" %").clamping(egui::SliderClamping::Never)).changed() {
                self.edit.sell.min_gain_percent = pct.min(1000) as f32;
            }
            ui.end_row();
            ui.label(t("et d'au moins", "and at least"));
            ui.add(egui::DragValue::new(&mut self.edit.sell.min_gain_rub).range(0..=10_000_000).speed(250.0).suffix(" ₽"))
                .on_hover_text(t("0 : pas de minimum", "0: no minimum"));
            ui.end_row();
            ui.label(t("Prix flea retenu", "Flea price used"));
            let refs = [
                (FleaReference::Last, t("Dernier prix bas (récent)", "Last low price (recent)")),
                (FleaReference::Average, t("Moyenne 24 h", "24 h average")),
                (FleaReference::Lowest, t("Le plus bas des deux (prudent)", "The lower of both (cautious)")),
            ];
            let current = refs.iter().find(|(r, _)| *r == self.edit.sell.flea_reference).map_or("", |(_, n)| *n);
            egui::ComboBox::from_id_salt("flea_ref").width(260.0).selected_text(current).show_ui(ui, |ui| {
                for (r, n) in refs {
                    ui.selectable_value(&mut self.edit.sell.flea_reference, r, n);
                }
            });
            ui.end_row();
        });

        section(ui, t("Taxe flea", "Flea fee"));
        hint(
            ui,
            t(
                "Taxe calculée avec la formule du jeu (tarkov.dev), réduite au niveau 3 du centre de renseignement. La compétence « gestion de la planque » augmente cette réduction.",
                "Fee computed with the game formula (tarkov.dev), reduced at Intelligence Center level 3. The Hideout management skill increases that reduction.",
            ),
        );
        let ic3 = self.edit.fees.intel_center_level >= 3;
        egui::Grid::new("fees").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            ui.label(t("Centre de renseignement", "Intelligence Center"));
            ui.add(egui::Slider::new(&mut self.edit.fees.intel_center_level, 0..=3).prefix(t("niveau ", "level ")));
            ui.end_row();
            ui.label(t("Réduction au niveau 3", "Level 3 reduction"));
            ui.add_enabled(ic3, egui::Slider::new(&mut self.edit.fees.intel_center_discount_percent, 0..=100).suffix(" %"))
                .on_hover_text(t("30 % dans le jeu", "30 % in game"));
            ui.end_row();
            ui.label(t("Gestion de la planque", "Hideout management"));
            ui.add_enabled(ic3, egui::Slider::new(&mut self.edit.fees.hideout_management_level, 0..=51).prefix(t("niveau ", "level ")));
            ui.end_row();
            ui.label(t("Réduction effective", "Effective reduction"));
            let f = &self.edit.fees;
            let eff =
                if ic3 { f64::from(f.intel_center_discount_percent) * (1.0 + f64::from(f.hideout_management_level) * 0.01) } else { 0.0 };
            ui.label(RichText::new(format!("{eff:.1} %")).strong());
            ui.end_row();
        });
    }

    fn tab_general(&mut self, ui: &mut egui::Ui) {
        section(ui, self.t("Jeu", "Game"));
        egui::Grid::new("general").num_columns(2).spacing([18.0, 8.0]).show(ui, |ui| {
            ui.label(self.t("Mode", "Mode"));
            ui.horizontal(|ui| {
                for m in GameMode::ALL {
                    ui.radio_value(&mut self.edit.general.game_mode, m, m.label());
                }
            });
            ui.end_row();
            ui.label(self.t("Langue du jeu", "Game language"));
            let auto = self.t("Automatique (réglages du jeu)", "Automatic (game settings)");
            language_combo(ui, "game_lang", &mut self.edit.general.game_language, auto, &Locale::ALL);
            ui.end_row();
            ui.label(self.t("Langue de Rublens", "Rublens language"));
            let auto = self.t("Automatique (Windows)", "Automatic (Windows)");
            language_combo(ui, "ui_lang", &mut self.edit.general.ui_language, auto, &[Locale::Fr, Locale::En]);
            ui.end_row();
            ui.label(self.t("Actualisation des prix", "Price refresh"));
            let mut min = (self.edit.data.refresh_interval_secs / 60) as u32;
            if ui.add(egui::Slider::new(&mut min, 1..=60).suffix(" min")).changed() {
                self.edit.data.refresh_interval_secs = u64::from(min) * 60;
            }
            ui.end_row();
        });

        section(ui, self.t("Mises à jour", "Updates"));
        ui.label(format!("{} {}", self.t("Version installée :", "Installed version:"), crate::update::CURRENT));
        let label = self.t(
            "Rechercher automatiquement (jamais installées sans votre accord)",
            "Check automatically (never installed without your consent)",
        );
        ui.checkbox(&mut self.edit.update.check, label);
        ui.add_enabled_ui(self.edit.update.check, |ui| {
            ui.horizontal(|ui| {
                ui.label(self.t("Toutes les", "Every"));
                ui.add(egui::Slider::new(&mut self.edit.update.interval_hours, 1..=48).suffix(" h"));
            });
        });
        if ui.button(self.t("Rechercher maintenant", "Check now")).clicked() {
            let msg = if self.notify && ts_overlay::notify_running(external::CHECK_UPDATE) {
                self.t(
                    "Recherche lancée : le résultat s'affiche à l'écran, et la mise à jour s'installe depuis le menu de l'icône ₽",
                    "Check started: the result shows on screen, and the update installs from the ₽ tray menu",
                )
            } else {
                self.t("Rublens n'est pas lancé", "Rublens is not running")
            };
            self.say(msg);
        }

        section(ui, self.t("Fichiers", "Files"));
        ui.horizontal(|ui| {
            if ui.button(self.t("Ouvrir config.toml", "Open config.toml")).clicked() {
                crate::app::open_with("notepad.exe", &self.paths.config_file);
            }
            if ui.button(self.t("Dossier des journaux", "Logs folder")).clicked() {
                crate::app::open_with("explorer.exe", &self.paths.logs_dir);
            }
        });
        ui.add_space(10.0);
        let label = if self.confirm_reset {
            self.t("Confirmer : tout remettre par défaut", "Confirm: reset everything")
        } else {
            self.t("Réinitialiser tous les réglages…", "Reset all settings…")
        };
        if ui.button(label).clicked() {
            if self.confirm_reset {
                self.edit = Settings::default();
                self.confirm_reset = false;
            } else {
                self.confirm_reset = true;
            }
        }
    }

    /// Carte d'exemple dessinée par le moteur de l'overlay.
    fn refresh_preview(&mut self, ctx: &egui::Context) {
        if self.preview_of.as_ref() == Some(&self.edit) {
            return;
        }
        self.preview_of = Some(self.edit.clone());
        let l = labels::for_locale(if self.fr() { Locale::Fr } else { Locale::En });
        let mut card = cards::sample_card(self.edit.overlay.fields, &self.edit.sell_rules(), l, self.edit.general.game_mode);
        if self.edit.overlay.display == DisplayMode::Panel && !self.edit.overlay.panel.locked {
            card.footer = Some(format!("{}\n{}", card.footer.take().unwrap_or_default(), l.panel_hint).trim().to_owned());
        }
        let scale = self.game_scale * self.edit.overlay.scale;
        let Ok((w, h, bgra)) = ts_overlay::render_preview(&card, &style(&self.edit), scale) else { return };
        let rgba: Vec<u8> = bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let image = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &rgba);
        match &mut self.preview {
            Some((tex, size)) => {
                tex.set(image, egui::TextureOptions::LINEAR);
                *size = (w, h);
            }
            None => self.preview = Some((ctx.load_texture("preview", image, egui::TextureOptions::LINEAR), (w, h))),
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading(self.t("Aperçu", "Preview"));
        hint(ui, self.t("Taille réelle sur votre écran de jeu.", "Actual size on your game screen."));
        let ppp = ui.ctx().pixels_per_point();
        if let Some((tex, (w, h))) = &self.preview {
            let max_w = ui.available_width() - 24.0;
            let mut size = Vec2::new(*w as f32 / ppp, *h as f32 / ppp);
            if size.x > max_w {
                size *= max_w / size.x;
            }
            egui::Frame::new().fill(Color32::from_rgb(28, 28, 28)).inner_margin(egui::Margin::same(12)).corner_radius(6.0).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.image((tex.id(), size));
            });
        }
        ui.add_space(12.0);
        ui.label(RichText::new(self.t("Position à l'écran", "Position on screen")).strong());
        self.placement_map(ui);
        ui.add_space(10.0);
        if ui.button(self.t("Tester en jeu (5 s)", "Test in game (5 s)")).clicked() {
            if self.edit != self.saved {
                self.save_now();
            }
            let ok = self.notify && ts_overlay::notify_running(external::PREVIEW);
            let msg = if ok {
                self.t("Aperçu affiché sur l'écran du jeu", "Preview shown on the game screen")
            } else {
                self.t("Rublens n'est pas lancé", "Rublens is not running")
            };
            self.say(msg);
        }
    }

    /// Plan de l'écran du jeu : où la carte se place autour d'une infobulle et
    /// d'une fenêtre d'inspection, ou où se trouve le panneau (déplaçable ici).
    fn placement_map(&mut self, ui: &mut egui::Ui) {
        let (gw, gh) = self.game_size;
        let width = ui.available_width() - 8.0;
        let k = width / gw as f32;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, gh as f32 * k), Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_rgb(24, 26, 27));
        painter.rect_stroke(rect, 4.0, Stroke::new(1.0, Color32::from_gray(70)), StrokeKind::Inside);
        let to_ui = |r: Rect| {
            egui::Rect::from_min_max(
                rect.min + Vec2::new(r.left as f32 * k, r.top as f32 * k),
                rect.min + Vec2::new(r.right as f32 * k, r.bottom as f32 * k),
            )
        };
        let screen = Rect::new(0, 0, gw as i32, gh as i32);
        let card = self.preview.as_ref().map_or((300, 160), |(_, s)| *s);
        let gold = GOLD.gamma_multiply(0.85);
        let font = egui::FontId::proportional(11.0);
        let o = &self.edit.overlay;
        match o.display {
            DisplayMode::Card => {
                let s = self.game_scale;
                let gap = (o.gap_px as f32 * s) as i32;
                // Objet survolé (2×1 cases) au centre.
                let item = Rect::from_xywh((gw as f32 * 0.55) as i32, (gh as f32 * 0.55) as i32, (126.0 * s) as u32, (63.0 * s) as u32);
                let p = ts_overlay::place(card, item, screen, gap, to_side(o.tooltip_side));
                painter.rect_filled(to_ui(item), 2.0, Color32::from_gray(90));
                painter.rect_filled(to_ui(Rect::from_xywh(p.x, p.y, card.0, card.1)), 2.0, gold);
                // Fenêtre d'inspection à gauche.
                let bar = Rect::from_xywh((gw as f32 * 0.08) as i32, (gh as f32 * 0.2) as i32, (560.0 * s) as u32, (21.0 * s) as u32);
                let window = Rect::new(bar.left, bar.top, bar.right, bar.top + (420.0 * s) as i32);
                let p = ts_overlay::place(card, bar, screen, gap, to_side(o.inspect_side));
                painter.rect_filled(to_ui(window), 2.0, Color32::from_gray(45));
                painter.rect_filled(to_ui(bar), 0.0, Color32::from_gray(100));
                painter.rect_filled(to_ui(Rect::from_xywh(p.x, p.y, card.0, card.1)), 2.0, gold);
                painter.text(
                    to_ui(window).center(),
                    egui::Align2::CENTER_CENTER,
                    self.t("inspection", "inspect"),
                    font.clone(),
                    Color32::from_gray(160),
                );
                painter.text(
                    to_ui(item).center_bottom() + Vec2::new(0.0, 8.0),
                    egui::Align2::CENTER_TOP,
                    self.t("objet", "item"),
                    font,
                    Color32::from_gray(160),
                );
            }
            DisplayMode::Panel => {
                let p = ts_overlay::panel_position(card, screen, o.panel.x, o.panel.y);
                let mut panel = Rect::from_xywh(p.x, p.y, card.0, card.1);
                if response.dragged() {
                    let d = response.drag_delta() / k;
                    panel = Rect::new(panel.left + d.x as i32, panel.top + d.y as i32, panel.right + d.x as i32, panel.bottom + d.y as i32);
                    let (x, y) = ts_overlay::panel_fractions(panel, screen);
                    self.edit.overlay.panel.x = x;
                    self.edit.overlay.panel.y = y;
                }
                let r = to_ui(panel);
                painter.rect_filled(r, 2.0, gold);
                painter.text(r.center(), egui::Align2::CENTER_CENTER, self.t("panneau", "panel"), font, Color32::BLACK);
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
                }
            }
        }
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl SettingsApp {
    fn draw(&mut self, ui: &mut egui::Ui) {
        self.handle_capture(ui);
        let ctx = ui.ctx().clone();
        self.refresh_preview(&ctx);

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let msg = self.status.as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(6)).map(|(m, _)| m.clone());
                match msg {
                    Some(m) => ui.label(RichText::new(m).color(GOLD)),
                    None => ui.label(
                        RichText::new(self.t(
                            "Les modifications sont enregistrées et appliquées automatiquement.",
                            "Changes are saved and applied automatically.",
                        ))
                        .weak(),
                    ),
                };
            });
        });
        egui::Panel::right("preview").resizable(false).exact_size(440.0).show(ui, |ui| {
            ui.add_space(8.0);
            egui::ScrollArea::vertical().id_salt("preview_scroll").show(ui, |ui| self.preview_panel(ui));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new("Rublens").color(GOLD));
                ui.add_space(12.0);
                for (tab, fr, en) in [
                    (Tab::Scan, "Scan", "Scan"),
                    (Tab::Display, "Affichage", "Display"),
                    (Tab::Look, "Apparence", "Look"),
                    (Tab::Content, "Contenu", "Content"),
                    (Tab::General, "Général", "General"),
                ] {
                    let label = self.t(fr, en);
                    ui.selectable_value(&mut self.tab, tab, RichText::new(label).size(15.0));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("settings_scroll").show(ui, |ui| {
                ui.set_max_width(560.0);
                match self.tab {
                    Tab::Scan => self.tab_scan(ui),
                    Tab::Display => self.tab_display(ui),
                    Tab::Look => self.tab_look(ui),
                    Tab::Content => self.tab_content(ui),
                    Tab::General => self.tab_general(ui),
                }
                ui.add_space(16.0);
            });
        });

        self.autosave(&ctx);
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(title).strong().size(15.0).color(Color32::from_gray(235)));
    ui.add_space(2.0);
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).weak());
    ui.add_space(4.0);
}

fn pct_slider(ui: &mut egui::Ui, v: &mut f32) {
    let mut pct = (*v * 100.0).round() as u32;
    if ui.add(egui::Slider::new(&mut pct, 0..=100).suffix(" %")).changed() {
        *v = pct as f32 / 100.0;
    }
}

fn language_combo(ui: &mut egui::Ui, id: &str, value: &mut LanguageSetting, auto: &str, choices: &[Locale]) {
    let current = match value {
        LanguageSetting::Auto => auto.to_owned(),
        LanguageSetting::Fixed(l) => l.native_name().to_owned(),
    };
    egui::ComboBox::from_id_salt(id).width(260.0).selected_text(current).show_ui(ui, |ui| {
        ui.selectable_value(value, LanguageSetting::Auto, auto);
        for &l in choices {
            ui.selectable_value(value, LanguageSetting::Fixed(l), l.native_name());
        }
    });
}

/// « Ctrl+Shift+ » d'après l'état des modificateurs.
fn mods(m: egui::Modifiers) -> String {
    let mut s = String::new();
    if m.ctrl {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Shift+");
    }
    s
}

/// Nom de touche compris par [`Hotkey`], à partir d'une touche egui.
fn key_name(key: egui::Key) -> Option<String> {
    use egui::Key as K;
    let alias = match key {
        K::ArrowUp => "Up",
        K::ArrowDown => "Down",
        K::ArrowLeft => "Left",
        K::ArrowRight => "Right",
        K::OpenBracket => "LeftBracket",
        K::CloseBracket => "RightBracket",
        K::Backtick => "Backquote",
        K::Plus | K::Equals => "Equals",
        _ => "",
    };
    let name = if alias.is_empty() { key.name() } else { alias };
    ts_config::Key::from_name(name).map(|k| k.name())
}

fn mtime(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Images de la documentation : la fenêtre de réglages, onglet par onglet,
/// rendue hors écran (rien ne s'affiche).
pub fn readme_shots(dir: &std::path::Path) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!("ts-readme-{}", std::process::id()));
    let paths = AppPaths::under(&tmp, true);
    paths.ensure_dirs()?;
    let (store, _) = ConfigStore::open(&paths.config_file)?;
    let mut app = SettingsApp::new(store, paths, false);
    app.edit.general.ui_language = LanguageSetting::Fixed(Locale::Fr);
    app.edit.fees.intel_center_level = 3;
    app.edit.fees.hideout_management_level = 20;
    app.edit.scan.auto.enabled = true;
    // Écran de référence fixe : les images ne dépendent pas de la machine.
    app.game_size = (2560, 1440);
    let ctx = egui::Context::default();
    ctx.set_visuals(visuals());
    ctx.set_fonts(fonts());
    let mut snap = crate::snapshot::Snapshot::new(ctx);
    let shots = [
        (Tab::Scan, DisplayMode::Card, "settings-scan.png"),
        (Tab::Display, DisplayMode::Panel, "settings-display.png"),
        (Tab::Content, DisplayMode::Card, "settings-content.png"),
    ];
    for (tab, display, file) in shots {
        app.tab = tab;
        app.edit.overlay.display = display;
        // Réglages de démonstration considérés comme enregistrés : rien
        // n'est écrit et la barre d'état reste neutre.
        app.saved = app.edit.clone();
        app.changed_at = None;
        app.status = None;
        let canvas = snap.render((1325, 900), 1.25, visuals().panel_fill, |ui| app.draw(ui));
        let frame =
            ts_capture::Frame { width: canvas.width, height: canvas.height, origin: ts_platform::Point::new(0, 0), bgra: canvas.to_bgra() };
        frame.save_png(&dir.join(file))?;
        println!("réglages → {file}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dossier temporaire propre au test, supprimé à la fin.
    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("ts-settings-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app(dir: &std::path::Path) -> SettingsApp {
        let paths = AppPaths::under(dir, true);
        paths.ensure_dirs().unwrap();
        let (store, _) = ConfigStore::open(&paths.config_file).unwrap();
        SettingsApp::new(store, paths, false)
    }

    fn frame(ctx: &egui::Context, app: &mut SettingsApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1060.0, 720.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.draw(ui));
        out.textures_delta.clear();
    }

    /// Chaque symbole écrit dans cette fenêtre (₽, flèches, pictogrammes)
    /// doit exister dans ses polices, sinon il s'affiche en carré vide.
    #[test]
    fn every_symbol_of_the_window_has_a_glyph() {
        let source = include_str!("settings_ui.rs");
        let mut symbols: Vec<char> = source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::chars)
            .filter(|&c| c as u32 >= 0x2000 && !c.is_alphanumeric())
            .collect();
        symbols.sort_unstable();
        symbols.dedup();
        assert!(symbols.contains(&'₽') && symbols.contains(&'↖'), "la recherche des symboles ne trouve rien : {symbols:?}");
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for family in [egui::FontId::proportional(14.0), egui::FontId::monospace(14.0)] {
                let missing: String = symbols.iter().filter(|&&c| !ui.fonts_mut(|f| f.has_glyph(&family, c))).collect();
                assert!(missing.is_empty(), "sans glyphe pour {family:?} : {missing}");
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn every_tab_draws_with_a_preview() {
        let dir = TempDir::new("tabs");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        for tab in [Tab::Scan, Tab::Display, Tab::Look, Tab::Content, Tab::General] {
            app.tab = tab;
            for display in [DisplayMode::Card, DisplayMode::Panel] {
                app.edit.overlay.display = display;
                frame(&ctx, &mut app, vec![]);
            }
        }
        let (_, (w, h)) = app.preview.as_ref().expect("aperçu dessiné");
        assert!(*w > 100 && *h > 60, "{w}x{h}");
    }

    #[test]
    fn changes_are_saved_after_a_pause() {
        let dir = TempDir::new("save");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        app.edit.scan.auto.enabled = true;
        app.edit.overlay.display = DisplayMode::Panel;
        frame(&ctx, &mut app, vec![]);
        std::thread::sleep(SAVE_DELAY + Duration::from_millis(50));
        frame(&ctx, &mut app, vec![]);
        let (store, _) = ConfigStore::open(&app.paths.config_file).unwrap();
        let saved = store.get();
        assert!(saved.scan.auto.enabled);
        assert_eq!(saved.overlay.display, DisplayMode::Panel);
    }

    #[test]
    fn hotkey_capture_takes_a_modified_click_but_not_a_plain_one() {
        let dir = TempDir::new("keys");
        let mut app = app(dir.path());
        let ctx = egui::Context::default();
        let click = |modifiers| egui::Event::PointerButton {
            pos: egui::pos2(5.0, 5.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        };
        app.capture = Some(Slot::Quick);
        frame(&ctx, &mut app, vec![click(egui::Modifiers::NONE)]);
        assert_eq!(app.capture, Some(Slot::Quick), "un clic seul est refusé");
        assert!(app.capture_error.is_some());
        frame(&ctx, &mut app, vec![click(egui::Modifiers::CTRL)]);
        assert_eq!(app.capture, None);
        assert_eq!(app.edit.scan.quick.hotkey.to_string(), "Ctrl+MouseLeft");

        app.capture = Some(Slot::Hover);
        let key =
            egui::Event::Key { key: egui::Key::F6, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::SHIFT };
        frame(&ctx, &mut app, vec![key]);
        assert_eq!(app.edit.scan.hover.hotkey.to_string(), "Shift+F6");
    }
}
