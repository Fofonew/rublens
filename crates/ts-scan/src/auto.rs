//! Scan automatique : **quand** lire l'écran.
//!
//! Logique pure (aucun appel système) : l'application lui donne la position
//! du curseur à intervalles réguliers et exécute les lectures qu'elle demande.
//! Rien n'est lu tant que le curseur bouge ; une fois immobile, une première
//! lecture a lieu après `rest`, puis de nouveaux essais toutes les `retry`
//! tant que rien n'est trouvé (au plus pendant `search`). Une fois l'objet
//! trouvé, une vérification toutes les `confirm` détecte un changement sans
//! mouvement (molette, objet déplacé), pendant au plus `hold`.

use std::time::{Duration, Instant};
use ts_platform::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoTiming {
    pub rest: Duration,
    pub retry: Duration,
    pub search: Duration,
    pub confirm: Duration,
    pub hold: Duration,
    /// Déplacement (pixels) en dessous duquel le curseur est immobile.
    pub tolerance: i32,
}

impl Default for AutoTiming {
    fn default() -> Self {
        AutoTiming {
            rest: Duration::from_millis(150),
            retry: Duration::from_millis(100),
            search: Duration::from_millis(2500),
            confirm: Duration::from_millis(400),
            hold: Duration::from_secs(20),
            tolerance: 2,
        }
    }
}

/// Décision pour un relevé du curseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Lire l'écran maintenant, puis appeler [`Dwell::probed`].
    Probe,
}

/// Suivi de l'immobilité du curseur.
#[derive(Debug, Clone)]
pub struct Dwell {
    timing: AutoTiming,
    last: Option<Point>,
    still_since: Option<Instant>,
    found_since: Option<Instant>,
    next: Option<Instant>,
}

impl Dwell {
    pub fn new(timing: AutoTiming) -> Self {
        Dwell { timing, last: None, still_since: None, found_since: None, next: None }
    }

    pub fn timing(&self) -> AutoTiming {
        self.timing
    }

    /// Lecture impossible (jeu en arrière-plan, raid, bouton enfoncé) : tout
    /// recommence au prochain arrêt du curseur.
    pub fn away(&mut self) {
        self.last = None;
        self.still_since = None;
        self.found_since = None;
        self.next = None;
    }

    /// Nouveau relevé du curseur.
    pub fn observe(&mut self, now: Instant, cursor: Point) -> Step {
        let t = self.timing.tolerance;
        let moved = self.last.is_none_or(|p| (p.x - cursor.x).abs() > t || (p.y - cursor.y).abs() > t);
        self.last = Some(cursor);
        if moved {
            self.still_since = Some(now);
            self.found_since = None;
            self.next = Some(now + self.timing.rest);
            return Step::Wait;
        }
        match self.next {
            Some(at) if now >= at => Step::Probe,
            _ => Step::Wait,
        }
    }

    /// Résultat de la lecture demandée : un objet a-t-il été trouvé ?
    pub fn probed(&mut self, now: Instant, found: bool) {
        let timing = self.timing;
        if found {
            let since = *self.found_since.get_or_insert(now);
            self.next = (now - since < timing.hold).then(|| now + timing.confirm);
            return;
        }
        if self.found_since.take().is_some() {
            // L'objet a disparu sans mouvement : nouvelle recherche.
            self.still_since = Some(now);
        }
        let searching = self.still_since.is_some_and(|s| now - s < timing.search);
        self.next = searching.then(|| now + timing.retry);
    }
}

/// En raid, le jeu ramène le curseur au centre exact de sa fenêtre à chaque
/// image : on ne lit alors jamais l'écran.
pub fn cursor_locked(client: Rect, cursor: Point) -> bool {
    let c = client.center();
    (cursor.x - c.x).abs() <= 1 && (cursor.y - c.y).abs() <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(base: Instant, v: u64) -> Instant {
        base + Duration::from_millis(v)
    }

    #[test]
    fn probes_only_once_the_cursor_rests() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(100, 100);
        assert_eq!(d.observe(t0, p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 40), Point::new(130, 100)), Step::Wait); // bouge
        assert_eq!(d.observe(ms(t0, 80), Point::new(131, 101)), Step::Wait); // immobile (tolérance)
        assert_eq!(d.observe(ms(t0, 160), Point::new(131, 101)), Step::Wait); // 120 ms seulement
        assert_eq!(d.observe(ms(t0, 200), Point::new(131, 101)), Step::Probe);
    }

    #[test]
    fn retries_then_gives_up() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        assert_eq!(d.observe(ms(t0, 150), p), Step::Probe);
        d.probed(ms(t0, 150), false);
        assert_eq!(d.observe(ms(t0, 200), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 250), p), Step::Probe);
        // Au-delà de `search`, plus d'essai tant que le curseur ne bouge pas.
        d.probed(ms(t0, 2600), false);
        assert_eq!(d.observe(ms(t0, 3000), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 3040), Point::new(50, 5)), Step::Wait);
        assert_eq!(d.observe(ms(t0, 3200), Point::new(50, 5)), Step::Probe);
    }

    #[test]
    fn confirms_while_found_then_stops() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        d.observe(ms(t0, 150), p);
        d.probed(ms(t0, 150), true);
        assert_eq!(d.observe(ms(t0, 500), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 560), p), Step::Probe);
        d.probed(ms(t0, 560), true);
        // Après `hold`, plus de vérification.
        d.probed(ms(t0, 21_000), true);
        assert_eq!(d.observe(ms(t0, 30_000), p), Step::Wait);
    }

    #[test]
    fn away_resets() {
        let t0 = Instant::now();
        let mut d = Dwell::new(AutoTiming::default());
        let p = Point::new(5, 5);
        d.observe(t0, p);
        d.away();
        assert_eq!(d.observe(ms(t0, 200), p), Step::Wait);
        assert_eq!(d.observe(ms(t0, 350), p), Step::Probe);
    }

    #[test]
    fn locked_cursor_is_the_window_center() {
        let client = Rect::new(0, 0, 3440, 1440);
        assert!(cursor_locked(client, Point::new(1720, 720)));
        assert!(!cursor_locked(client, Point::new(1655, 240)));
    }
}
