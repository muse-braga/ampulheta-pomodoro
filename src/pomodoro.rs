//! Máquina de estados física do Pomodoro.
//!
//! A areia é a verdade: o tempo restante é a quantidade de areia no bulbo
//! superior dividida pelo fluxo constante. Virar a ampulheta inverte
//! decorrido e restante. Quando a areia zera, a fase conta como concluída
//! e a próxima fase fica pronta, esperando a virada do usuário para começar;
//! nunca avança sozinha.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Focus => "Foco",
            Phase::ShortBreak => "Pausa curta",
            Phase::LongBreak => "Pausa longa",
        }
    }
    pub fn is_break(self) -> bool {
        !matches!(self, Phase::Focus)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunState {
    /// Pronta para começar: areia toda em cima, esperando a primeira virada
    /// ou retomada. Também é o estado após uma fase concluir.
    WaitingFlip,
    /// Areia caindo.
    Running,
    /// Deitada de lado; o tempo não corre.
    LyingPaused,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Durations {
    pub focus_min: u32,
    pub short_break_min: u32,
    pub long_break_min: u32,
    pub blocks_until_long_break: u32,
}

impl Default for Durations {
    fn default() -> Self {
        Self {
            focus_min: 25,
            short_break_min: 5,
            long_break_min: 15,
            blocks_until_long_break: 2,
        }
    }
}

impl Durations {
    pub fn phase_seconds(&self, phase: Phase) -> f64 {
        let min = match phase {
            Phase::Focus => self.focus_min,
            Phase::ShortBreak => self.short_break_min,
            Phase::LongBreak => self.long_break_min,
        };
        (min.max(1) as f64) * 60.0
    }
    /// A maior duração configurada define a capacidade total da ampulheta;
    /// o reservatório guarda o excedente das fases mais curtas.
    pub fn capacity_seconds(&self) -> f64 {
        [Phase::Focus, Phase::ShortBreak, Phase::LongBreak]
            .iter()
            .map(|p| self.phase_seconds(*p))
            .fold(0.0_f64, f64::max)
    }
    /// Fração da capacidade ocupada pela areia de uma fase (fluxo igual).
    pub fn sand_fraction(&self, phase: Phase) -> f32 {
        (self.phase_seconds(phase) / self.capacity_seconds()) as f32
    }
}

/// Eventos emitidos pela máquina de estados para a camada de apresentação
/// (som, notificação, animação).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    PhaseCompleted(Phase),
    Flipped,
    LaidDown,
    StoodUp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pomodoro {
    pub durations: Durations,
    pub phase: Phase,
    pub state: RunState,
    /// Segundos de areia ainda no bulbo superior (tempo restante).
    pub remaining_s: f64,
    /// Blocos de foco concluídos no ciclo atual.
    pub completed_blocks: u32,
    /// Total de blocos de foco concluídos (histórico da sessão restaurada).
    pub total_blocks: u32,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Self::new(Durations::default())
    }
}

impl Pomodoro {
    pub fn new(durations: Durations) -> Self {
        Self {
            remaining_s: durations.phase_seconds(Phase::Focus),
            durations,
            phase: Phase::Focus,
            state: RunState::WaitingFlip,
            completed_blocks: 0,
            total_blocks: 0,
        }
    }

    pub fn phase_total_s(&self) -> f64 {
        self.durations.phase_seconds(self.phase)
    }

    pub fn elapsed_s(&self) -> f64 {
        (self.phase_total_s() - self.remaining_s).max(0.0)
    }

    /// Fração da areia da fase que ainda está no bulbo superior (0..=1).
    pub fn top_fraction(&self) -> f32 {
        let total = self.phase_total_s();
        if total <= 0.0 {
            return 0.0;
        }
        (self.remaining_s / total).clamp(0.0, 1.0) as f32
    }

    pub fn next_phase(&self) -> Phase {
        match self.phase {
            Phase::Focus => {
                if self.completed_blocks + 1 >= self.durations.blocks_until_long_break.max(1) {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        }
    }

    /// Avança o relógio. Só corre em `Running`. Retorna evento se a areia
    /// zerou neste passo: a fase conta como concluída e a próxima fica
    /// pronta esperando a virada.
    pub fn tick(&mut self, dt_s: f64) -> Option<Event> {
        if self.state != RunState::Running || dt_s <= 0.0 {
            return None;
        }
        self.remaining_s -= dt_s;
        if self.remaining_s > 0.0 {
            return None;
        }
        Some(self.complete_phase())
    }

    fn complete_phase(&mut self) -> Event {
        let finished = self.phase;
        if finished == Phase::Focus {
            self.completed_blocks += 1;
            self.total_blocks += 1;
        }
        let next = self.next_phase_after(finished);
        if finished == Phase::LongBreak {
            self.completed_blocks = 0;
        }
        self.phase = next;
        self.remaining_s = self.phase_total_s();
        self.state = RunState::WaitingFlip;
        Event::PhaseCompleted(finished)
    }

    fn next_phase_after(&self, finished: Phase) -> Phase {
        match finished {
            Phase::Focus => {
                if self.completed_blocks >= self.durations.blocks_until_long_break.max(1) {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        }
    }

    /// Virada física (scroll): inverte decorrido e restante.
    /// - Esperando virada: começa a fase pronta.
    /// - Rodando: inverte o tempo e continua rodando.
    /// - Deitada: levanta já virando e retoma com o tempo invertido.
    pub fn flip(&mut self) -> Event {
        match self.state {
            RunState::WaitingFlip => {
                self.state = RunState::Running;
            }
            RunState::Running | RunState::LyingPaused => {
                let total = self.phase_total_s();
                self.remaining_s = (total - self.remaining_s).clamp(0.0, total);
                self.state = RunState::Running;
            }
        }
        Event::Flipped
    }

    /// Pausar deita a ampulheta de lado; retomar levanta para o mesmo lado.
    pub fn toggle_pause(&mut self) -> Option<Event> {
        match self.state {
            RunState::Running | RunState::WaitingFlip => {
                self.state = RunState::LyingPaused;
                Some(Event::LaidDown)
            }
            RunState::LyingPaused => {
                // Levantar retoma a queda se ainda há areia em cima; se a
                // fase estava pronta (areia cheia), continua esperando a
                // virada, como uma ampulheta real recém-apoiada.
                if self.remaining_s < self.phase_total_s() {
                    self.state = RunState::Running;
                } else {
                    self.state = RunState::WaitingFlip;
                }
                Some(Event::StoodUp)
            }
        }
    }

    /// Reiniciar a fase atual: areia toda de volta para cima, esperando.
    pub fn restart_phase(&mut self) {
        self.remaining_s = self.phase_total_s();
        self.state = RunState::WaitingFlip;
    }

    /// Pular para a próxima fase sem contar bloco.
    pub fn skip_phase(&mut self) {
        let next = self.next_phase();
        if self.phase == Phase::LongBreak {
            self.completed_blocks = 0;
        }
        self.phase = next;
        self.remaining_s = self.phase_total_s();
        self.state = RunState::WaitingFlip;
    }

    /// Zerar o ciclo inteiro.
    pub fn reset_cycle(&mut self) {
        self.phase = Phase::Focus;
        self.completed_blocks = 0;
        self.remaining_s = self.phase_total_s();
        self.state = RunState::WaitingFlip;
    }

    /// Aplica novas durações preservando a proporção da fase atual.
    pub fn apply_durations(&mut self, durations: Durations) {
        let fraction = self.top_fraction() as f64;
        self.durations = durations;
        self.remaining_s = self.phase_total_s() * fraction;
    }

    /// Ao fechar/reabrir ou suspender: restaura deitada, esperando retomar.
    /// O tempo nunca conta com o app fechado nem durante a suspensão.
    pub fn prepare_for_restore(&mut self) {
        if self.state == RunState::Running {
            self.state = RunState::LyingPaused;
        }
    }
}

pub fn format_mm_ss(seconds: f64) -> String {
    let total = seconds.ceil().max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast() -> Pomodoro {
        Pomodoro::new(Durations {
            focus_min: 25,
            short_break_min: 5,
            long_break_min: 15,
            blocks_until_long_break: 2,
        })
    }

    #[test]
    fn comeca_esperando_virada_com_areia_cheia() {
        let p = fast();
        assert_eq!(p.state, RunState::WaitingFlip);
        assert_eq!(p.remaining_s, 25.0 * 60.0);
        assert_eq!(p.top_fraction(), 1.0);
    }

    #[test]
    fn virada_comeca_e_inverte_decorrido_restante() {
        let mut p = fast();
        p.flip();
        assert_eq!(p.state, RunState::Running);
        p.tick(600.0); // 10 decorridos, 15 restantes
        assert_eq!(p.remaining_s, 900.0);
        p.flip(); // física: vira para 10 restantes, 15 decorridos
        assert_eq!(p.remaining_s, 600.0);
        assert_eq!(p.elapsed_s(), 900.0);
        assert_eq!(p.state, RunState::Running);
    }

    #[test]
    fn zerou_conta_fase_e_espera_virada() {
        let mut p = fast();
        p.flip();
        let ev = p.tick(25.0 * 60.0 + 5.0);
        assert_eq!(ev, Some(Event::PhaseCompleted(Phase::Focus)));
        assert_eq!(p.completed_blocks, 1);
        assert_eq!(p.phase, Phase::ShortBreak);
        assert_eq!(p.state, RunState::WaitingFlip);
        assert_eq!(p.remaining_s, 5.0 * 60.0);
        // Não avança sozinha: tick sem virada não faz nada.
        assert_eq!(p.tick(60.0), None);
        assert_eq!(p.remaining_s, 5.0 * 60.0);
    }

    #[test]
    fn pausa_longa_apos_dois_blocos() {
        let mut p = fast();
        for _ in 0..2 {
            p.flip();
            p.tick(p.remaining_s + 1.0); // conclui foco
            if p.phase == Phase::ShortBreak {
                p.flip();
                p.tick(p.remaining_s + 1.0); // conclui pausa curta
            }
        }
        assert_eq!(p.phase, Phase::LongBreak);
        p.flip();
        let ev = p.tick(p.remaining_s + 1.0);
        assert_eq!(ev, Some(Event::PhaseCompleted(Phase::LongBreak)));
        assert_eq!(p.completed_blocks, 0);
        assert_eq!(p.phase, Phase::Focus);
        assert_eq!(p.total_blocks, 2);
    }

    #[test]
    fn areia_proporcional_com_fluxo_igual() {
        let d = Durations::default();
        assert_eq!(d.sand_fraction(Phase::Focus), 1.0);
        assert!((d.sand_fraction(Phase::ShortBreak) - 0.2).abs() < 1e-6);
        assert!((d.sand_fraction(Phase::LongBreak) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn pausar_deita_e_retomar_levanta_mesmo_lado() {
        let mut p = fast();
        p.flip();
        p.tick(120.0);
        assert_eq!(p.toggle_pause(), Some(Event::LaidDown));
        assert_eq!(p.state, RunState::LyingPaused);
        assert_eq!(p.tick(600.0), None); // deitada o tempo não corre
        assert_eq!(p.remaining_s, 25.0 * 60.0 - 120.0);
        assert_eq!(p.toggle_pause(), Some(Event::StoodUp));
        assert_eq!(p.state, RunState::Running);
        assert_eq!(p.remaining_s, 25.0 * 60.0 - 120.0);
    }

    #[test]
    fn scroll_deitada_levanta_virando_e_inverte() {
        let mut p = fast();
        p.flip();
        p.tick(600.0); // 15 restantes
        p.toggle_pause();
        p.flip(); // levanta virando: 10 restantes
        assert_eq!(p.state, RunState::Running);
        assert_eq!(p.remaining_s, 600.0);
    }

    #[test]
    fn restaurar_fica_deitada_esperando() {
        let mut p = fast();
        p.flip();
        p.tick(300.0);
        p.prepare_for_restore();
        assert_eq!(p.state, RunState::LyingPaused);
        assert_eq!(p.remaining_s, 25.0 * 60.0 - 300.0);
    }

    #[test]
    fn pular_e_zerar_nao_contam_bloco() {
        let mut p = fast();
        p.skip_phase();
        assert_eq!(p.phase, Phase::ShortBreak);
        assert_eq!(p.completed_blocks, 0);
        p.reset_cycle();
        assert_eq!(p.phase, Phase::Focus);
        assert_eq!(p.state, RunState::WaitingFlip);
    }

    #[test]
    fn formato_mm_ss() {
        assert_eq!(format_mm_ss(25.0 * 60.0), "25:00");
        assert_eq!(format_mm_ss(61.2), "01:02");
        assert_eq!(format_mm_ss(0.0), "00:00");
    }
}
