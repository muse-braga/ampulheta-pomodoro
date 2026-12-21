//! Configurações e persistência de estado.
//!
//! Tudo fica em um único JSON na pasta de configuração do usuário
//! (%APPDATA%\ampulheta-pomodoro no Windows). Ao reabrir, a ampulheta
//! restaura como fechou: deitada, esperando retomar.

use crate::pomodoro::{Durations, Pomodoro};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub durations: Durations,
    /// Volume 0.0..=1.0 dos sons físicos e do sino.
    pub volume: f32,
    pub muted: bool,
    pub always_on_top: bool,
    pub start_with_windows: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            durations: Durations::default(),
            volume: 0.8,
            muted: false,
            always_on_top: true,
            start_with_windows: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Default for WindowState {
    fn default() -> Self {
        // Proporção travada da ampulheta em pé: largura : altura = 1 : 2.
        Self {
            x: 80,
            y: 80,
            width: 220,
            height: 440,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Persisted {
    pub settings: Settings,
    pub pomodoro: Option<Pomodoro>,
    pub window: WindowState,
}

pub fn config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "ampulheta-pomodoro")
        .map(|dirs| dirs.config_dir().to_path_buf())
}

pub fn state_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("estado.json"))
}

pub fn load() -> Persisted {
    let Some(path) = state_path() else {
        return Persisted::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Persisted::default();
    };
    let mut persisted: Persisted = serde_json::from_str(&text).unwrap_or_default();
    if let Some(pomodoro) = persisted.pomodoro.as_mut() {
        // Tempo não conta com o app fechado: restaura deitada.
        pomodoro.prepare_for_restore();
        pomodoro.durations = persisted.settings.durations;
    }
    persisted
}

pub fn save(persisted: &Persisted) {
    let Some(dir) = config_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(text) = serde_json::to_string_pretty(persisted) {
        let tmp = dir.join("estado.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("estado.json"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padroes_da_especificacao() {
        let s = Settings::default();
        assert_eq!(s.durations.focus_min, 25);
        assert_eq!(s.durations.short_break_min, 5);
        assert_eq!(s.durations.long_break_min, 15);
        assert_eq!(s.durations.blocks_until_long_break, 2);
        assert!(s.always_on_top);
        assert!(!s.start_with_windows);
        assert!(!s.muted);
    }

    #[test]
    fn persistencia_serializa_e_restaura_deitada() {
        let mut persisted = Persisted::default();
        let mut pomodoro = Pomodoro::default();
        pomodoro.flip();
        pomodoro.tick(60.0);
        persisted.pomodoro = Some(pomodoro);
        let text = serde_json::to_string(&persisted).unwrap();
        let mut restored: Persisted = serde_json::from_str(&text).unwrap();
        let p = restored.pomodoro.as_mut().unwrap();
        p.prepare_for_restore();
        assert_eq!(p.state, crate::pomodoro::RunState::LyingPaused);
        assert_eq!(p.remaining_s, 24.0 * 60.0);
    }
}
