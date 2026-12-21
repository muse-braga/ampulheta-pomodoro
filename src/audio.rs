//! Sons 100% sintetizados em código (nenhum asset de terceiros).
//!
//! A síntese é pura e multiplataforma (testável no Linux); só a reprodução
//! usa rodio, e apenas no Windows, onde a dependência está declarada.
//! Falha de dispositivo de áudio nunca derruba o app: o stream é aberto
//! preguiçosamente e qualquer erro vira silêncio.

/// Taxa de amostragem de todos os buffers sintetizados (mono, f32).
pub const SAMPLE_RATE: u32 = 44_100;

fn clamp_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Gerador de ruído determinístico próprio (xorshift32), sem crate rand.
/// Mesma semente => mesmo som em toda execução.
struct XorShift32(u32);

impl XorShift32 {
    fn new(seed: u32) -> Self {
        // Semente zero travaria o xorshift em zero para sempre.
        Self(if seed == 0 { 0x9E37_79B9 } else { seed })
    }

    /// Próxima amostra de ruído branco em [-1, 1).
    fn next_white(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        // 24 bits altos -> [0, 1) -> [-1, 1)
        ((x >> 8) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
    }
}

/// Sino de latão suave: parciais inarmônicas típicas de sino (hum, prima,
/// terça menor, quinta, nominal e parciais altas) com decaimento
/// exponencial, as altas morrendo mais rápido que as graves.
///
/// `strikes` toques espaçados de 0,55 s (1 = fim de pausa, 2 = fim de foco,
/// por convenção do app; 0 devolve silêncio vazio). Cada toque tem cauda de
/// ~2,2 s. `volume` em 0..=1.
pub fn synth_bell(strikes: u32, volume: f32) -> Vec<f32> {
    let volume = clamp_volume(volume);
    if strikes == 0 {
        return Vec::new();
    }
    if volume == 0.0 {
        // Ainda assim devolve a duração esperada em silêncio, para quem
        // agenda pela duração do buffer não quebrar.
        return vec![0.0; (bell_duration(strikes) * SAMPLE_RATE as f32) as usize];
    }

    // (razão para a fundamental, amplitude, tau de decaimento em segundos)
    const PARTIALS: &[(f32, f32, f32)] = &[
        (0.50, 0.30, 1.60),  // hum
        (1.00, 0.55, 1.15),  // prima
        (1.183, 0.32, 0.85), // terça menor (o "caráter" do sino)
        (1.506, 0.22, 0.65), // quinta
        (2.00, 0.38, 0.55),  // nominal
        (2.74, 0.16, 0.32),
        (3.36, 0.10, 0.22),
        (4.07, 0.06, 0.14),
        (5.43, 0.03, 0.08),
    ];
    const FUNDAMENTAL: f32 = 784.0; // G5, brilhante sem ser estridente
    const SPACING: f32 = 0.55;
    const TAIL: f32 = 2.2;
    const ATTACK: f32 = 0.004; // rampa curta: sem clique, com "batida"

    let total = SPACING * (strikes - 1) as f32 + TAIL;
    let len = (total * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0f32; len];
    // Soma das amplitudes para normalizar o pico para ~0,8 * volume.
    let amp_sum: f32 = PARTIALS.iter().map(|p| p.1).sum();
    let gain = 0.8 * volume / amp_sum;

    for strike in 0..strikes {
        let start = (strike as f32 * SPACING * SAMPLE_RATE as f32) as usize;
        for i in start..len {
            let t = (i - start) as f32 / SAMPLE_RATE as f32;
            if t > TAIL {
                break;
            }
            let attack = (t / ATTACK).min(1.0);
            let mut sample = 0.0f32;
            for &(ratio, amp, tau) in PARTIALS {
                let freq = FUNDAMENTAL * ratio;
                let decay = (-t / tau).exp();
                sample += amp * decay * (std::f32::consts::TAU * freq * t).sin();
            }
            out[i] += gain * attack * sample;
        }
    }
    for s in &mut out {
        *s = s.clamp(-1.0, 1.0);
    }
    out
}

fn bell_duration(strikes: u32) -> f32 {
    if strikes == 0 {
        0.0
    } else {
        0.55 * (strikes - 1) as f32 + 2.2
    }
}

/// Areia tombando ao virar a ampulheta: ruído branco determinístico por um
/// passa-baixas de um polo cuja abertura varre (fecha-abre-fecha), com
/// envelope de ~0,6 s (ataque macio, cauda longa). `volume` em 0..=1.
pub fn synth_flip(volume: f32) -> Vec<f32> {
    let volume = clamp_volume(volume);
    const DURATION: f32 = 0.6;
    let len = (DURATION * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0f32; len];
    if volume == 0.0 {
        return out;
    }

    let mut rng = XorShift32::new(0xA990_2026);
    let mut lp = 0.0f32; // estado do passa-baixas
    let mut peak = 0.0f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / SAMPLE_RATE as f32;
        let x = t / DURATION; // 0..1
                              // Envelope: sobe em ~90 ms, desce exponencialmente até o fim.
        let attack = (t / 0.09).min(1.0);
        let envelope = attack * (-3.2 * x).exp() + attack * 0.15 * (1.0 - x);
        // Coeficiente do passa-baixas varrendo: areia começa fina, engrossa
        // no meio do tombo e afina de novo.
        let sweep = (std::f32::consts::PI * x).sin(); // 0 -> 1 -> 0
        let alpha = 0.04 + 0.16 * sweep;
        lp += alpha * (rng.next_white() - lp);
        let sample = lp * envelope;
        peak = peak.max(sample.abs());
        *slot = sample;
    }
    if peak > 0.0 {
        let gain = 0.55 * volume / peak;
        for s in &mut out {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }
    }
    out
}

/// Pouso de madeira: batida curta e grave (senoide com pitch caindo de
/// ~110 Hz para ~62 Hz + parcial + clique de ruído filtrado), decaimento
/// rápido, ~0,28 s. `volume` em 0..=1.
pub fn synth_land(volume: f32) -> Vec<f32> {
    let volume = clamp_volume(volume);
    const DURATION: f32 = 0.28;
    let len = (DURATION * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0f32; len];
    if volume == 0.0 {
        return out;
    }

    let mut rng = XorShift32::new(0x1A2B_3C4D);
    let mut lp = 0.0f32;
    let mut phase = 0.0f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / SAMPLE_RATE as f32;
        // Pitch cai rápido, como madeira assentando.
        let freq = 62.0 + 48.0 * (-t / 0.045).exp();
        phase += std::f32::consts::TAU * freq / SAMPLE_RATE as f32;
        let body = phase.sin() * (-t / 0.075).exp();
        let partial = (2.76 * phase).sin() * 0.35 * (-t / 0.03).exp();
        // Clique inicial: ruído bem filtrado, só nos primeiros ~35 ms.
        lp += 0.25 * (rng.next_white() - lp);
        let click = lp * 0.8 * (-t / 0.012).exp();
        let attack = (t / 0.002).min(1.0);
        *slot = (0.75 * volume * attack * (body + partial + click)).clamp(-1.0, 1.0);
    }
    out
}

/// Reprodutor dos sons sintetizados.
///
/// No Windows mantém vivo o stream de saída do rodio
/// (`MixerDeviceSink`, aberto preguiçosamente no primeiro som); nos demais
/// sistemas é um no-op. `muted` ou volume 0 não toca nada. Qualquer falha
/// de dispositivo vira silêncio, nunca panic.
pub struct AudioPlayer {
    #[cfg(target_os = "windows")]
    sink: Option<rodio::MixerDeviceSink>,
}

impl Default for AudioPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioPlayer {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "windows")]
            sink: None,
        }
    }

    pub fn play_bell(&mut self, strikes: u32, volume: f32, muted: bool) {
        if muted || clamp_volume(volume) == 0.0 || strikes == 0 {
            return;
        }
        self.play(synth_bell(strikes, volume));
    }

    pub fn play_flip(&mut self, volume: f32, muted: bool) {
        if muted || clamp_volume(volume) == 0.0 {
            return;
        }
        self.play(synth_flip(volume));
    }

    pub fn play_land(&mut self, volume: f32, muted: bool) {
        if muted || clamp_volume(volume) == 0.0 {
            return;
        }
        self.play(synth_land(volume));
    }

    #[cfg(target_os = "windows")]
    fn play(&mut self, samples: Vec<f32>) {
        if samples.is_empty() {
            return;
        }
        // Abre o dispositivo no primeiro uso; se falhar, tenta de novo no
        // próximo som (o usuário pode ter conectado um fone depois).
        if self.sink.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut sink) => {
                    sink.log_on_drop(false);
                    self.sink = Some(sink);
                }
                Err(_) => return,
            }
        }
        if let Some(sink) = &self.sink {
            let buffer = rodio::buffer::SamplesBuffer::new(
                std::num::NonZero::new(1).expect("1 canal"),
                std::num::NonZero::new(SAMPLE_RATE).expect("taxa não-zero"),
                samples,
            );
            // Mixer: sons simultâneos se somam em vez de enfileirar.
            sink.mixer().add(buffer);
        }
    }

    #[cfg(not(target_os = "windows"))]
    fn play(&mut self, _samples: Vec<f32>) {
        // Sem reprodução fora do Windows; a síntese continua testável.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s * s).sum()
    }

    fn assert_healthy(samples: &[f32], expected_secs: f32) {
        assert!(!samples.is_empty(), "buffer vazio");
        let secs = samples.len() as f32 / SAMPLE_RATE as f32;
        assert!(
            (secs - expected_secs).abs() < 0.05,
            "duração {secs:.3}s, esperada ~{expected_secs:.3}s"
        );
        let p = peak(samples);
        assert!(p > 0.05, "silêncio ou quase: pico {p}");
        assert!(p <= 1.0, "pico fora de [-1, 1]: {p}");
        assert!(samples.iter().all(|s| s.is_finite()), "amostra não-finita");
        // Decaimento: energia do último décimo bem menor que a do primeiro.
        let tenth = samples.len() / 10;
        let head = energy(&samples[..tenth]);
        let tail = energy(&samples[samples.len() - tenth..]);
        assert!(tail < head, "sem decaimento: início {head}, fim {tail}");
    }

    #[test]
    fn bell_one_strike() {
        assert_healthy(&synth_bell(1, 1.0), 2.2);
    }

    #[test]
    fn bell_two_strikes_longer_than_one() {
        let one = synth_bell(1, 0.8);
        let two = synth_bell(2, 0.8);
        assert!(two.len() > one.len());
        assert_healthy(&two, 2.75);
    }

    #[test]
    fn bell_zero_strikes_is_empty_and_zero_volume_is_silent() {
        assert!(synth_bell(0, 1.0).is_empty());
        let silent = synth_bell(2, 0.0);
        assert_eq!(peak(&silent), 0.0);
        assert!(!silent.is_empty());
    }

    #[test]
    fn flip_is_healthy() {
        assert_healthy(&synth_flip(1.0), 0.6);
    }

    #[test]
    fn land_is_healthy() {
        assert_healthy(&synth_land(1.0), 0.28);
    }

    #[test]
    fn volume_scales_and_clamps() {
        let full = peak(&synth_bell(1, 1.0));
        let half = peak(&synth_bell(1, 0.5));
        assert!(half < full && half > 0.0);
        assert!(peak(&synth_flip(7.0)) <= 1.0);
        assert_eq!(peak(&synth_land(f32::NAN)), 0.0);
    }

    #[test]
    fn noise_is_deterministic() {
        assert_eq!(synth_flip(0.7), synth_flip(0.7));
        assert_eq!(synth_land(0.7), synth_land(0.7));
    }

    #[test]
    fn player_never_panics() {
        let mut player = AudioPlayer::new();
        player.play_bell(2, 0.5, false);
        player.play_bell(1, 0.0, false);
        player.play_flip(0.5, true);
        player.play_land(0.5, false);
    }
}
