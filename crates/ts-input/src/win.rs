use crate::{HotkeyEvent, HotkeySource, InputError, RegistrationFailure};
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use ts_config::{Hotkey, Modifiers};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT};

/// Écoute un ensemble de raccourcis sur un thread dédié.
///
/// Pour changer les raccourcis (réglages modifiés), on arrête l'écouteur et on
/// en démarre un nouveau : l'opération prend moins d'une milliseconde.
pub struct HotkeyListener<A> {
    thread_id: u32,
    handle: Option<JoinHandle<()>>,
    mouse: Option<MousePoller>,
    events: Receiver<HotkeyEvent<A>>,
}

/// Période de lecture des boutons de souris.
const MOUSE_POLL: Duration = Duration::from_millis(8);

/// Boutons de souris (« Shift+MouseLeft ») : `RegisterHotKey` ne les gère pas.
/// Plutôt qu'un hook (synchrone : il retarde chaque clic du jeu) ou Raw Input
/// (un message par mouvement, des milliers par seconde avec une souris
/// rapide), on lit l'état des boutons ~125 fois par seconde : un clic dure
/// bien plus de 8 ms, le coût est négligeable et le clic n'est ni retardé ni
/// consommé (le jeu le reçoit normalement).
struct MousePoller {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MousePoller {
    fn start<A: Clone + Send + 'static>(bindings: Vec<(A, Hotkey)>, events: Sender<HotkeyEvent<A>>) -> Option<MousePoller> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("ts-mouse".into())
            .spawn(move || {
                let mut was_down = vec![true; bindings.len()]; // pas de déclenchement au démarrage
                while !flag.load(Ordering::Relaxed) {
                    std::thread::sleep(MOUSE_POLL);
                    let mods = current_modifiers();
                    for (i, (action, hk)) in bindings.iter().enumerate() {
                        let down = key_down(hk.key.vk());
                        if down && !was_down[i] && mods == hk.modifiers {
                            let ev = HotkeyEvent { action: action.clone(), hotkey: *hk, at: Instant::now() };
                            if events.send(ev).is_err() {
                                return;
                            }
                        }
                        was_down[i] = down;
                    }
                }
            })
            .ok()?;
        Some(MousePoller { stop, handle: Some(handle) })
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn key_down(vk: u16) -> bool {
    // Bit de poids fort : touche enfoncée maintenant.
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

/// Modificateurs enfoncés en ce moment.
fn current_modifiers() -> Modifiers {
    let mut m = Modifiers::NONE;
    for (vk, flag) in [(VK_CONTROL.0, Modifiers::CTRL), (VK_MENU.0, Modifiers::ALT), (VK_SHIFT.0, Modifiers::SHIFT)] {
        if key_down(vk) {
            m = m.union(flag);
        }
    }
    if key_down(VK_LWIN.0) || key_down(VK_RWIN.0) {
        m = m.union(Modifiers::WIN);
    }
    m
}

impl<A: Clone + Send + 'static> HotkeyListener<A> {
    /// Enregistre les raccourcis et démarre l'écoute. Les raccourcis qui n'ont
    /// pas pu être enregistrés (déjà pris par une autre application, bouton de
    /// souris…) sont renvoyés sans faire échouer les autres.
    pub fn start(bindings: Vec<(A, Hotkey)>) -> Result<(Self, Vec<RegistrationFailure>), InputError> {
        let (event_tx, event_rx) = unbounded();
        let (ready_tx, ready_rx) = bounded(1);
        let (mouse_bindings, bindings): (Vec<_>, Vec<_>) = bindings.into_iter().partition(|(_, hk)| hk.key.is_mouse_button());
        let mouse = if mouse_bindings.is_empty() { None } else { MousePoller::start(mouse_bindings, event_tx.clone()) };

        let handle = std::thread::Builder::new()
            .name("ts-hotkeys".into())
            .spawn(move || unsafe {
                // Force la création de la file de messages du thread avant de
                // communiquer son identifiant (sinon PostThreadMessage échoue).
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let thread_id = GetCurrentThreadId();

                let mut failures = Vec::new();
                let mut registered = Vec::new();
                for (i, (_, hk)) in bindings.iter().enumerate() {
                    let id = i as i32 + 1;
                    match RegisterHotKey(None, id, to_win32(hk.modifiers) | MOD_NOREPEAT, u32::from(hk.key.vk())) {
                        Ok(()) => registered.push(id),
                        Err(e) => failures
                            .push(RegistrationFailure {
                                hotkey: *hk, reason: format!("déjà utilisé par une autre application ? ({e})")
                            }),
                    }
                }
                let _ = ready_tx.send((thread_id, failures));

                loop {
                    let r = GetMessageW(&mut msg, None, 0, 0);
                    if r.0 == 0 || r.0 == -1 {
                        break; // WM_QUIT ou erreur
                    }
                    if msg.message == WM_HOTKEY {
                        let idx = msg.wParam.0.wrapping_sub(1);
                        if let Some((action, hk)) = bindings.get(idx) {
                            let ev = HotkeyEvent { action: action.clone(), hotkey: *hk, at: Instant::now() };
                            if event_tx.send(ev).is_err() {
                                break; // plus personne n'écoute
                            }
                        }
                    }
                }
                for id in registered {
                    let _ = UnregisterHotKey(None, id);
                }
            })
            .map_err(|_| InputError::ThreadStart)?;

        let (thread_id, failures) = ready_rx.recv().map_err(|_| InputError::ThreadStart)?;
        for f in &failures {
            tracing::warn!("raccourci {} non enregistré : {}", f.hotkey, f.reason);
        }
        Ok((HotkeyListener { thread_id, handle: Some(handle), mouse, events: event_rx }, failures))
    }
}

impl<A> HotkeyListener<A> {
    pub fn events(&self) -> &Receiver<HotkeyEvent<A>> {
        &self.events
    }

    /// Arrête l'écoute et libère les raccourcis.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(m) = self.mouse.as_mut() {
            m.shutdown();
        }
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = h.join();
        }
    }
}

impl<A> HotkeySource<A> for HotkeyListener<A> {
    fn events(&self) -> &Receiver<HotkeyEvent<A>> {
        &self.events
    }
}

impl<A> Drop for HotkeyListener<A> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn to_win32(m: Modifiers) -> HOT_KEY_MODIFIERS {
    let mut out = HOT_KEY_MODIFIERS(0);
    if m.contains(Modifiers::CTRL) {
        out |= MOD_CONTROL;
    }
    if m.contains(Modifiers::ALT) {
        out |= MOD_ALT;
    }
    if m.contains(Modifiers::SHIFT) {
        out |= MOD_SHIFT;
    }
    if m.contains(Modifiers::WIN) {
        out |= MOD_WIN;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_mapping() {
        let m = Modifiers::CTRL.union(Modifiers::SHIFT);
        assert_eq!(to_win32(m), MOD_CONTROL | MOD_SHIFT);
        assert_eq!(to_win32(Modifiers::NONE), HOT_KEY_MODIFIERS(0));
    }

    #[test]
    fn start_and_stop_cleanly() {
        // Raccourci improbable pour ne pas gêner la machine de développement.
        let hk: Hotkey = "Ctrl+Alt+Shift+F23".parse().unwrap();
        // Bouton de souris : lu par scrutation, jamais simulé ni consommé.
        let mouse: Hotkey = "Ctrl+Alt+Shift+MouseX2".parse().unwrap();
        let (listener, failures) = HotkeyListener::start(vec![("test", hk), ("mouse", mouse)]).unwrap();
        assert!(failures.is_empty(), "{failures:?}");
        std::thread::sleep(Duration::from_millis(30));
        assert!(listener.events().try_recv().is_err());
        listener.stop();
    }
}
