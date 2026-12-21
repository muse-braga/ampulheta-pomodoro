//! Contrato entre a lógica do app e o renderizador.
//!
//! A camada de aplicação descreve a cena a cada quadro; o renderizador
//! (wgpu) desenha o objeto 3D, a areia híbrida, a sombra de contato e os
//! painéis 2D (hover e configurações) sobre fundo transparente.

/// Retângulo em coordenadas normalizadas da janela (0..=1, origem no
/// canto superior esquerdo), usado para layout e teste de clique dos
/// painéis desenhados pelo renderizador.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Debug, Default)]
pub struct PanelRow {
    pub label: String,
    pub value: String,
    pub minus: Rect,
    pub plus: Rect,
    /// Linha de alternância (liga/desliga) sem botões -/+.
    pub toggle: bool,
    pub toggle_on: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Panel {
    pub title: String,
    pub rect: Rect,
    pub rows: Vec<PanelRow>,
    /// Índice da linha sob o mouse, para destaque.
    pub hovered_row: Option<usize>,
    pub footer: String,
}

#[derive(Clone, Debug, Default)]
pub struct SceneState {
    /// Rotação da ampulheta no plano da tela, em radianos. 0 = em pé,
    /// PI = virada, PI/2 = deitada. A animação de virada interpola aqui.
    pub rotation_rad: f32,
    /// Inclinação leve ao arrastar, em radianos.
    pub tilt_rad: f32,
    /// Elevação ao arrastar: 0 apoiada, 1 levantada (sombra afasta e
    /// o objeto cresce levemente).
    pub lift: f32,
    /// Balanço de pouso, em radianos, decai até zero.
    pub wobble_rad: f32,
    /// Fração da capacidade total ocupada pela areia da fase (0..=1).
    /// O restante fica no reservatório visível na base.
    pub sand_amount: f32,
    /// Fração da areia da fase ainda no bulbo superior (0..=1).
    pub sand_top: f32,
    /// Areia caindo neste instante (filete e partículas ativos).
    pub flowing: bool,
    /// Tempo acumulado para animação de partículas e brilhos.
    pub time_s: f32,
    /// Linhas do hover (tempo restante e fase). `None` = sem hover.
    pub hover_lines: Option<Vec<String>>,
    /// Painel de configurações aberto, se houver.
    pub panel: Option<Panel>,
}
