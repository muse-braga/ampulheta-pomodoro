//! Captura offscreen da ampulheta para avaliação visual, sem janela.
//!
//! Uso: captura [saida.png] [foco|pausa|deitada|hover|configuracoes|grande|cor]

use ampulheta_pomodoro::render::render_offscreen;
use ampulheta_pomodoro::scene::{Panel, PanelRow, Rect, SceneState};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).map(String::as_str).unwrap_or("captura.png");
    let mode = args.get(2).map(String::as_str).unwrap_or("foco");

    let (scene, width, height) = match mode {
        "pausa" => (
            SceneState {
                sand_amount: 0.2,
                sand_top: 0.55,
                flowing: true,
                time_s: 3.0,
                ..Default::default()
            },
            440,
            880,
        ),
        "deitada" => (
            SceneState {
                rotation_rad: std::f32::consts::FRAC_PI_2,
                sand_amount: 1.0,
                sand_top: 0.6,
                flowing: false,
                time_s: 3.0,
                ..Default::default()
            },
            880,
            440,
        ),
        "hover" => (
            SceneState {
                sand_amount: 1.0,
                sand_top: 0.72,
                flowing: true,
                time_s: 3.0,
                hover_lines: Some(vec!["18:04".into(), "Foco".into()]),
                ..Default::default()
            },
            440,
            880,
        ),
        "configuracoes" => {
            let rect = Rect {
                x: 0.04,
                y: 0.16,
                w: 0.92,
                h: 0.68,
            };
            let labels = [
                ("Foco (min)", "25", false, false),
                ("Pausa curta (min)", "5", false, false),
                ("Pausa longa (min)", "15", false, false),
                ("Blocos até pausa longa", "2", false, false),
                ("Volume", "80%", false, false),
                ("Som", "", true, true),
                ("Sempre no topo", "", true, true),
                ("Iniciar com o Windows", "", true, false),
            ];
            let row_h = (rect.h - 0.14) / labels.len() as f32;
            let rows = labels
                .iter()
                .enumerate()
                .map(|(i, (label, value, toggle, on))| PanelRow {
                    label: label.to_string(),
                    value: value.to_string(),
                    minus: Rect {
                        x: rect.x + rect.w - 0.30,
                        y: rect.y + 0.09 + i as f32 * row_h,
                        w: 0.12,
                        h: row_h * 0.9,
                    },
                    plus: Rect {
                        x: rect.x + rect.w - 0.15,
                        y: rect.y + 0.09 + i as f32 * row_h,
                        w: 0.12,
                        h: row_h * 0.9,
                    },
                    toggle: *toggle,
                    toggle_on: *on,
                })
                .collect();
            (
                SceneState {
                    sand_amount: 1.0,
                    sand_top: 0.8,
                    flowing: false,
                    time_s: 3.0,
                    panel: Some(Panel {
                        title: "Configurações".into(),
                        rect,
                        rows,
                        hovered_row: Some(0),
                        footer: "Clique fora para fechar".into(),
                    }),
                    ..Default::default()
                },
                440,
                880,
            )
        }
        "grande" | "cor" => (
            SceneState {
                sand_amount: 1.0,
                sand_top: 0.72,
                flowing: true,
                time_s: 3.0,
                ..Default::default()
            },
            880,
            1760,
        ),
        _ => (
            SceneState {
                sand_amount: 1.0,
                sand_top: 0.72,
                flowing: true,
                time_s: 3.0,
                ..Default::default()
            },
            440,
            880,
        ),
    };

    match render_offscreen(&scene, width, height) {
        Ok(rgba) => {
            // Compõe sobre fundo claro xadrez para avaliar a transparência.
            let mut composed = vec![0u8; rgba.len()];
            for y in 0..height {
                for x in 0..width {
                    let i = ((y * width + x) * 4) as usize;
                    // Xadrez claro; no modo "cor", xadrez saturado
                    // magenta/ciano para provar a transparência.
                    let even = (x / 16 + y / 16) % 2 == 0;
                    let checker: [f32; 3] = if mode == "cor" {
                        if even {
                            [230.0, 30.0, 200.0]
                        } else {
                            [20.0, 200.0, 220.0]
                        }
                    } else if even {
                        [235.0; 3]
                    } else {
                        [205.0; 3]
                    };
                    let a = rgba[i + 3] as f32 / 255.0;
                    for c in 0..3 {
                        // rgba é pré-multiplicado.
                        composed[i + c] =
                            (rgba[i + c] as f32 + checker[c] * (1.0 - a)).min(255.0) as u8;
                    }
                    composed[i + 3] = 255;
                }
            }
            let img = image::RgbaImage::from_raw(width, height, composed)
                .expect("buffer de imagem válido");
            img.save(out).expect("salvar PNG");
            println!("captura salva em {out} ({width}x{height}, modo {mode})");
        }
        Err(err) => {
            eprintln!("captura offscreen indisponível: {err}");
            std::process::exit(1);
        }
    }
}
