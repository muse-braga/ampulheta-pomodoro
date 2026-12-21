//! Ampulheta Pomodoro: objeto 3D transparente, areia física e sons
//! sintetizados. A especificação completa está em `docs/especificacao.md`.

// Laços com índice são intencionais na geração de malhas e na síntese de
// áudio; funções de desenho 2D recebem geometria e cor explicitamente.
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::chunks_exact_to_as_chunks
)]

pub mod audio;
pub mod config;
pub mod geometry;
pub mod platform;
pub mod pomodoro;
pub mod render;
pub mod scene;
pub mod shaders;
