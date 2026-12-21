//! Ampulheta Pomodoro: apenas o objeto na tela.
//!
//! Janela transparente sem moldura; scroll vira a ampulheta (física: inverte
//! decorrido e restante), arrastar move, bordas invisíveis redimensionam com
//! proporção travada, hover mostra tempo e fase, botão direito abre o menu,
//! pausar deita de lado. Fecha e reabre como estava, deitada esperando.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use ampulheta_pomodoro::audio::AudioPlayer;
use ampulheta_pomodoro::config::{self, Persisted, Settings, WindowState};
use ampulheta_pomodoro::platform::{MenuAction, MenuState, Platform};
use ampulheta_pomodoro::pomodoro::{format_mm_ss, Event, Phase, Pomodoro, RunState};
use ampulheta_pomodoro::render::Renderer;
use ampulheta_pomodoro::scene::{Panel, PanelRow, Rect, SceneState};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId, WindowLevel};

const EDGE_PX: f64 = 12.0;
const HOVER_DELAY: Duration = Duration::from_millis(500);
const FLIP_SECS: f32 = 0.9;
const LAY_SECS: f32 = 0.7;

#[derive(Clone, Copy, PartialEq)]
enum AnimKind {
    Flip,
    Lay,
    Stand,
}

struct Anim {
    kind: AnimKind,
    from: f32,
    to: f32,
    started: Instant,
    duration: f32,
}

struct DragState {
    press_cursor: (f64, f64),
    start_outer: PhysicalPosition<i32>,
    moved: bool,
    /// Arrasto nativo do Windows em curso (loop modal do sistema,
    /// sincronizado com o DWM: sem o flicker de mover na mão).
    native: bool,
    /// O arrasto nativo falhou: cai para mover manualmente, coalescido
    /// para um movimento por quadro em `update`.
    native_failed: bool,
    pending_outer: Option<PhysicalPosition<i32>>,
}

struct App {
    settings: Settings,
    pomodoro: Pomodoro,
    window_state: WindowState,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    platform: Option<Platform>,
    audio: AudioPlayer,
    rotation: f32,
    anim: Option<Anim>,
    lift: f32,
    tilt: f32,
    wobble: f32,
    wobble_vel: f32,
    cursor: Option<(f64, f64)>,
    cursor_still_since: Option<Instant>,
    dragging: Option<DragState>,
    panel_open: bool,
    panel_hovered: Option<usize>,
    hidden_by_fullscreen: bool,
    last_frame: Instant,
    last_save: Instant,
    last_fullscreen_check: Instant,
    started_at: Instant,
    enforcing_aspect: bool,
    /// Posição mudou e ainda não foi gravada (gravar a cada evento de
    /// movimento travava o arrasto com escrita em disco).
    save_dirty: bool,
}

impl App {
    fn new() -> Self {
        let persisted = config::load();
        let mut pomodoro = persisted
            .pomodoro
            .clone()
            .unwrap_or_else(|| Pomodoro::new(persisted.settings.durations));
        pomodoro.durations = persisted.settings.durations;
        let rotation = if pomodoro.state == RunState::LyingPaused {
            std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        Self {
            settings: persisted.settings,
            pomodoro,
            window_state: persisted.window,
            window: None,
            renderer: None,
            platform: None,
            audio: AudioPlayer::new(),
            rotation,
            anim: None,
            lift: 0.0,
            tilt: 0.0,
            wobble: 0.0,
            wobble_vel: 0.0,
            cursor: None,
            cursor_still_since: None,
            dragging: None,
            panel_open: false,
            panel_hovered: None,
            hidden_by_fullscreen: false,
            last_frame: Instant::now(),
            last_save: Instant::now(),
            last_fullscreen_check: Instant::now(),
            started_at: Instant::now(),
            enforcing_aspect: false,
            save_dirty: false,
        }
    }

    fn lying(&self) -> bool {
        self.pomodoro.state == RunState::LyingPaused
    }

    fn save(&mut self) {
        self.last_save = Instant::now();
        if let Some(window) = &self.window {
            if let Ok(pos) = window.outer_position() {
                let size = window.inner_size();
                self.window_state = WindowState {
                    x: pos.x,
                    y: pos.y,
                    width: size.width.max(80),
                    height: size.height.max(80),
                };
            }
        }
        let mut pomodoro = self.pomodoro.clone();
        pomodoro.prepare_for_restore();
        config::save(&Persisted {
            settings: self.settings.clone(),
            pomodoro: Some(pomodoro),
            window: self.window_state.clone(),
        });
    }

    fn menu_state(&self) -> MenuState {
        MenuState {
            header_next: format!("Próxima: {}", self.pomodoro.next_phase().label()),
            header_blocks: format!("Blocos concluídos: {}", self.pomodoro.completed_blocks),
            paused: self.lying(),
            muted: self.settings.muted,
            always_on_top: self.settings.always_on_top,
        }
    }

    fn refresh_menu(&mut self) {
        let state = self.menu_state();
        if let Some(platform) = &mut self.platform {
            platform.set_menu_state(&state);
        }
    }

    fn start_anim(&mut self, kind: AnimKind, delta: f32, duration: f32) {
        self.anim = Some(Anim {
            kind,
            from: self.rotation,
            to: self.rotation + delta,
            started: Instant::now(),
            duration,
        });
    }

    fn do_flip(&mut self, scroll_up: bool) {
        if self.anim.is_some() {
            return; // toques extras durante a virada são ignorados
        }
        let was_lying = self.lying();
        self.pomodoro.flip();
        let sign = if scroll_up { 1.0 } else { -1.0 };
        let delta = if was_lying {
            sign * std::f32::consts::FRAC_PI_2
        } else {
            sign * std::f32::consts::PI
        };
        self.start_anim(AnimKind::Flip, delta, FLIP_SECS);
        self.audio
            .play_flip(self.settings.volume, self.settings.muted);
        self.swap_window_aspect_if_needed();
        self.refresh_menu();
        self.save();
    }

    fn do_toggle_pause(&mut self) {
        if self.anim.is_some() {
            return;
        }
        match self.pomodoro.toggle_pause() {
            Some(Event::LaidDown) => {
                self.start_anim(AnimKind::Lay, std::f32::consts::FRAC_PI_2, LAY_SECS);
            }
            Some(Event::StoodUp) => {
                self.start_anim(AnimKind::Stand, -std::f32::consts::FRAC_PI_2, LAY_SECS);
            }
            _ => {}
        }
        self.swap_window_aspect_if_needed();
        self.refresh_menu();
        self.save();
    }

    fn swap_window_aspect_if_needed(&mut self) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size();
        let lying = self.lying();
        let is_landscape = size.width > size.height;
        if lying != is_landscape {
            let _ = window.request_inner_size(PhysicalSize::new(size.height, size.width));
        }
    }

    fn handle_menu_action(&mut self, action: MenuAction, event_loop: &ActiveEventLoop) {
        match action {
            MenuAction::PauseResume => self.do_toggle_pause(),
            MenuAction::Restart => {
                self.pomodoro.restart_phase();
                self.refresh_menu();
                self.save();
            }
            MenuAction::Skip => {
                self.pomodoro.skip_phase();
                self.refresh_menu();
                self.save();
            }
            MenuAction::Reset => {
                self.pomodoro.reset_cycle();
                self.refresh_menu();
                self.save();
            }
            MenuAction::ToggleMute => {
                self.settings.muted = !self.settings.muted;
                self.refresh_menu();
                self.save();
            }
            MenuAction::OpenSettings => {
                self.panel_open = true;
            }
            MenuAction::ToggleAlwaysOnTop => {
                self.settings.always_on_top = !self.settings.always_on_top;
                if let Some(window) = &self.window {
                    window.set_window_level(if self.settings.always_on_top {
                        WindowLevel::AlwaysOnTop
                    } else {
                        WindowLevel::Normal
                    });
                }
                self.refresh_menu();
                self.save();
            }
            MenuAction::Quit => {
                self.save();
                event_loop.exit();
            }
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn settings_panel(&self) -> Panel {
        let d = &self.settings.durations;
        let rows_def: Vec<(String, String, bool, bool)> = vec![
            (
                "Foco (min)".into(),
                format!("{}", d.focus_min),
                false,
                false,
            ),
            (
                "Pausa curta (min)".into(),
                format!("{}", d.short_break_min),
                false,
                false,
            ),
            (
                "Pausa longa (min)".into(),
                format!("{}", d.long_break_min),
                false,
                false,
            ),
            (
                "Blocos até pausa longa".into(),
                format!("{}", d.blocks_until_long_break),
                false,
                false,
            ),
            (
                "Volume".into(),
                format!("{}%", (self.settings.volume * 100.0).round() as i32),
                false,
                false,
            ),
            ("Som".into(), String::new(), true, !self.settings.muted),
            (
                "Sempre no topo".into(),
                String::new(),
                true,
                self.settings.always_on_top,
            ),
            (
                "Iniciar com o Windows".into(),
                String::new(),
                true,
                self.settings.start_with_windows,
            ),
        ];
        let rect = Rect {
            x: 0.04,
            y: 0.16,
            w: 0.92,
            h: 0.68,
        };
        let row_h = (rect.h - 0.14) / rows_def.len() as f32;
        let rows = rows_def
            .into_iter()
            .enumerate()
            .map(|(i, (label, value, toggle, toggle_on))| {
                let y = rect.y + 0.09 + i as f32 * row_h;
                PanelRow {
                    label,
                    value,
                    minus: Rect {
                        x: rect.x + rect.w - 0.30,
                        y,
                        w: 0.12,
                        h: row_h * 0.9,
                    },
                    plus: Rect {
                        x: rect.x + rect.w - 0.15,
                        y,
                        w: 0.12,
                        h: row_h * 0.9,
                    },
                    toggle,
                    toggle_on,
                }
            })
            .collect();
        Panel {
            title: "Configurações".into(),
            rect,
            rows,
            hovered_row: self.panel_hovered,
            footer: "Clique fora para fechar".into(),
        }
    }

    fn panel_click(&mut self, nx: f32, ny: f32) {
        let panel = self.settings_panel();
        if !panel.rect.contains(nx, ny) {
            self.panel_open = false;
            self.save();
            return;
        }
        for (i, row) in panel.rows.iter().enumerate() {
            let row_rect = Rect {
                x: panel.rect.x,
                y: row.minus.y,
                w: panel.rect.w,
                h: row.minus.h,
            };
            if !row_rect.contains(nx, ny) {
                continue;
            }
            if row.toggle {
                match i {
                    5 => self.settings.muted = !self.settings.muted,
                    6 => {
                        self.settings.always_on_top = !self.settings.always_on_top;
                        if let Some(window) = &self.window {
                            window.set_window_level(if self.settings.always_on_top {
                                WindowLevel::AlwaysOnTop
                            } else {
                                WindowLevel::Normal
                            });
                        }
                    }
                    7 => {
                        self.settings.start_with_windows = !self.settings.start_with_windows;
                        if let Some(platform) = &self.platform {
                            platform.set_autostart(self.settings.start_with_windows);
                        }
                    }
                    _ => {}
                }
            } else {
                let delta: i32 = if row.plus.contains(nx, ny) {
                    1
                } else if row.minus.contains(nx, ny) {
                    -1
                } else {
                    0
                };
                if delta != 0 {
                    let d = &mut self.settings.durations;
                    let adjust = |value: &mut u32, min: u32, max: u32| {
                        *value = (*value as i32 + delta).clamp(min as i32, max as i32) as u32;
                    };
                    match i {
                        0 => adjust(&mut d.focus_min, 1, 180),
                        1 => adjust(&mut d.short_break_min, 1, 60),
                        2 => adjust(&mut d.long_break_min, 1, 120),
                        3 => adjust(&mut d.blocks_until_long_break, 1, 12),
                        4 => {
                            self.settings.volume =
                                (self.settings.volume + delta as f32 * 0.1).clamp(0.0, 1.0);
                            self.audio
                                .play_land(self.settings.volume, self.settings.muted);
                        }
                        _ => {}
                    }
                    let durations = self.settings.durations;
                    self.pomodoro.apply_durations(durations);
                }
            }
            break;
        }
        self.refresh_menu();
        self.save();
    }

    fn scene(&self) -> SceneState {
        let hover_lines = if self.panel_open {
            None
        } else if self
            .cursor_still_since
            .map(|t| t.elapsed() >= HOVER_DELAY)
            .unwrap_or(false)
            && self.cursor.is_some()
            && self.dragging.is_none()
        {
            Some(vec![
                format_mm_ss(self.pomodoro.remaining_s),
                self.pomodoro.phase.label().to_string(),
            ])
        } else {
            None
        };
        SceneState {
            rotation_rad: self.rotation,
            tilt_rad: self.tilt,
            lift: self.lift,
            wobble_rad: self.wobble,
            sand_amount: self.settings.durations.sand_fraction(self.pomodoro.phase),
            sand_top: self.pomodoro.top_fraction(),
            flowing: self.pomodoro.state == RunState::Running && self.anim.is_none(),
            time_s: self.started_at.elapsed().as_secs_f32(),
            hover_lines,
            panel: if self.panel_open {
                Some(self.settings_panel())
            } else {
                None
            },
        }
    }

    fn update(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;

        // Suspensão/hibernação: salto grande de relógio não conta como
        // tempo de fase; a ampulheta deita e espera retomar.
        if dt > 3.0 && self.pomodoro.state == RunState::Running {
            self.do_toggle_pause();
        } else if let Some(Event::PhaseCompleted(finished)) = self.pomodoro.tick(dt.min(1.0)) {
            let strikes = if finished == Phase::Focus { 1 } else { 2 };
            self.audio
                .play_bell(strikes, self.settings.volume, self.settings.muted);
            if self.hidden_by_fullscreen {
                if let Some(platform) = &self.platform {
                    let body = format!(
                        "{} concluída. Próxima: {} — vire a ampulheta para começar.",
                        finished.label(),
                        self.pomodoro.phase.label()
                    );
                    platform.notify("Ampulheta Pomodoro", &body);
                }
            }
            self.refresh_menu();
            self.save();
        }

        if let Some(anim) = &self.anim {
            let t = (anim.started.elapsed().as_secs_f32() / anim.duration).clamp(0.0, 1.0);
            let eased = ease_in_out(t);
            self.rotation = anim.from + (anim.to - anim.from) * eased;
            if t >= 1.0 {
                let kind = anim.kind;
                self.rotation = anim.to;
                self.anim = None;
                self.wobble_vel = match kind {
                    AnimKind::Flip => 0.55,
                    AnimKind::Lay | AnimKind::Stand => 0.35,
                };
                self.audio
                    .play_land(self.settings.volume, self.settings.muted);
                self.save();
            }
        }

        let dtf = dt.min(0.05) as f32;
        let accel = -90.0 * self.wobble - 7.0 * self.wobble_vel;
        self.wobble_vel += accel * dtf;
        self.wobble += self.wobble_vel * dtf;
        if self.wobble.abs() < 0.0005 && self.wobble_vel.abs() < 0.005 {
            self.wobble = 0.0;
            self.wobble_vel = 0.0;
        }

        let lift_target = if self.dragging.as_ref().map(|d| d.moved).unwrap_or(false) {
            1.0
        } else {
            0.0
        };
        self.lift += (lift_target - self.lift) * (dtf * 10.0).min(1.0);
        self.tilt *= (1.0 - dtf * 6.0).max(0.0);

        if now.duration_since(self.last_fullscreen_check) >= Duration::from_millis(500) {
            self.last_fullscreen_check = now;
            let fullscreen = self
                .platform
                .as_ref()
                .map(|p| p.other_app_fullscreen())
                .unwrap_or(false);
            if fullscreen != self.hidden_by_fullscreen {
                self.hidden_by_fullscreen = fullscreen;
                if let Some(window) = &self.window {
                    window.set_visible(!fullscreen);
                }
            }
        }

        // Drena ações de menu sem segurar o empréstimo da plataforma.
        let mut actions = Vec::new();
        if let Some(platform) = &mut self.platform {
            while let Some(action) = platform.poll_action() {
                actions.push(action);
            }
        }
        for action in actions {
            self.handle_menu_action(action, event_loop);
        }

        if self.pomodoro.state == RunState::Running
            && now.duration_since(self.last_save) >= Duration::from_secs(5)
        {
            self.save();
        }

        if self.save_dirty
            && self.dragging.is_none()
            && now.duration_since(self.last_save) >= Duration::from_millis(400)
        {
            self.save_dirty = false;
            self.save();
        }
        // Arrasto manual (reserva): um movimento por quadro, não um
        // por evento de mouse.
        if let Some(drag) = &mut self.dragging {
            if let Some(pos) = drag.pending_outer.take() {
                if let Some(window) = &self.window {
                    window.set_outer_position(pos);
                }
            }
        }

        let active = self.pomodoro.state == RunState::Running
            || self.dragging.is_some()
            || self.anim.is_some()
            || self.wobble != 0.0
            || self.lift > 0.001
            || self.panel_open
            || self
                .cursor_still_since
                .map(|t| t.elapsed() < HOVER_DELAY + Duration::from_millis(100))
                .unwrap_or(false);
        if active && !self.hidden_by_fullscreen {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::Poll);
        } else {
            // Parada/pausada: não renderiza à toa.
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(250)));
        }
    }

    fn edge_direction(&self, x: f64, y: f64) -> Option<ResizeDirection> {
        let window = self.window.as_ref()?;
        let size = window.inner_size();
        let (w, h) = (size.width as f64, size.height as f64);
        let left = x <= EDGE_PX;
        let right = x >= w - EDGE_PX;
        let top = y <= EDGE_PX;
        let bottom = y >= h - EDGE_PX;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        }
    }
}

fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let ws = &self.window_state;
        let (mut width, mut height) = (ws.width.max(120), ws.height.max(120));
        if self.lying() && width < height {
            std::mem::swap(&mut width, &mut height);
        }
        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes()
            .with_title("Ampulheta Pomodoro")
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(true)
            // Nasce oculta: só aparece depois do primeiro quadro
            // transparente apresentado (sem flash/retângulo branco).
            .with_visible(false)
            // Tamanho/posição salvos são físicos; aplicar como lógicos
            // dessincronizava a swapchain em telas com escala.
            .with_inner_size(PhysicalSize::new(width, height))
            .with_position(PhysicalPosition::new(ws.x, ws.y))
            .with_window_level(if self.settings.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs
                .with_skip_taskbar(true)
                // Sem a superfície de redirecionamento branca do GDI
                // atrás do objeto (só pode ser definido na criação).
                .with_no_redirection_bitmap(true)
                .with_undecorated_shadow(false);
        }
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                eprintln!("falha ao criar janela: {err}");
                event_loop.exit();
                return;
            }
        };
        match Renderer::new(window.clone()) {
            Ok(mut renderer) => {
                let size = window.inner_size();
                renderer.resize(size.width, size.height);
                self.renderer = Some(renderer);
            }
            Err(err) => {
                eprintln!("falha ao iniciar renderizador: {err}");
                event_loop.exit();
                return;
            }
        }
        self.platform = Some(Platform::new(&window));
        self.window = Some(window);
        // Primeiro quadro antes de mostrar a janela.
        let scene = self.scene();
        if let Some(renderer) = &mut self.renderer {
            let _ = renderer.render(&scene);
        }
        if let Some(window) = &self.window {
            window.set_visible(true);
        }
        self.refresh_menu();
        if self.settings.start_with_windows {
            if let Some(platform) = &self.platform {
                platform.set_autostart(true);
            }
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.save();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
                if !self.enforcing_aspect && size.width > 0 && size.height > 0 {
                    let (target_w, target_h) = if self.lying() {
                        (size.width, (size.width / 2).max(60))
                    } else {
                        ((size.height / 2).max(60), size.height)
                    };
                    if (target_w as i32 - size.width as i32).abs() > 2
                        || (target_h as i32 - size.height as i32).abs() > 2
                    {
                        self.enforcing_aspect = true;
                        if let Some(window) = &self.window {
                            let _ =
                                window.request_inner_size(PhysicalSize::new(target_w, target_h));
                        }
                    }
                } else {
                    self.enforcing_aspect = false;
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::Moved(_) => {
                // Não grava em disco a cada evento: marca e o update
                // grava com debounce (era causa do arrasto travado).
                self.save_dirty = true;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let prev = self.cursor;
                self.cursor = Some((position.x, position.y));
                if prev
                    .map(|(px, py)| (px - position.x).abs() + (py - position.y).abs() > 2.0)
                    .unwrap_or(true)
                {
                    self.cursor_still_since = Some(Instant::now());
                }
                if let Some(window) = &self.window {
                    let size = window.inner_size();
                    let ny = position.y as f32 / size.height.max(1) as f32;
                    if self.panel_open {
                        let panel = self.settings_panel();
                        self.panel_hovered = panel
                            .rows
                            .iter()
                            .position(|row| ny >= row.minus.y && ny <= row.minus.y + row.minus.h);
                        window.set_cursor(CursorIcon::Pointer);
                    } else if let Some(dir) = self.edge_direction(position.x, position.y) {
                        window.set_cursor(match dir {
                            ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
                            ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
                            ResizeDirection::NorthEast | ResizeDirection::SouthWest => {
                                CursorIcon::NeswResize
                            }
                            _ => CursorIcon::NwseResize,
                        });
                    } else {
                        window.set_cursor(CursorIcon::Grab);
                    }
                    if self.panel_open {
                        window.request_redraw();
                    }
                }
                let mut start_native = false;
                if let Some(drag) = &mut self.dragging {
                    let dx = position.x - drag.press_cursor.0;
                    let dy = position.y - drag.press_cursor.1;
                    if dx.abs() + dy.abs() > 5.0 {
                        drag.moved = true;
                    }
                    if drag.moved && !drag.native {
                        self.tilt = (dx as f32 * 0.0006).clamp(-0.06, 0.06);
                        if drag.native_failed {
                            drag.pending_outer = Some(PhysicalPosition::new(
                                drag.start_outer.x + dx.round() as i32,
                                drag.start_outer.y + dy.round() as i32,
                            ));
                        } else {
                            start_native = true;
                        }
                    }
                }
                if start_native {
                    // Arrasto nativo: o Windows move a janela no loop
                    // modal dele, sincronizado com a composição.
                    self.cursor_still_since = None;
                    self.lift = 1.0;
                    let ok = self
                        .window
                        .as_ref()
                        .map(|w| w.drag_window().is_ok())
                        .unwrap_or(false);
                    if let Some(drag) = &mut self.dragging {
                        drag.native = ok;
                        drag.native_failed = !ok;
                    }
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                self.cursor_still_since = None;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some((x, y)) = self.cursor else { return };
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => {
                        if self.panel_open {
                            if let Some(window) = self.window.clone() {
                                let size = window.inner_size();
                                self.panel_click(
                                    x as f32 / size.width.max(1) as f32,
                                    y as f32 / size.height.max(1) as f32,
                                );
                                window.request_redraw();
                            }
                        } else if let Some(dir) = self.edge_direction(x, y) {
                            if let Some(window) = &self.window {
                                let _ = window.drag_resize_window(dir);
                            }
                        } else if let Some(window) = &self.window {
                            let start_outer = window
                                .outer_position()
                                .unwrap_or(PhysicalPosition::new(0, 0));
                            self.dragging = Some(DragState {
                                press_cursor: (x, y),
                                start_outer,
                                moved: false,
                                native: false,
                                native_failed: false,
                                pending_outer: None,
                            });
                            window.set_cursor(CursorIcon::Grabbing);
                        }
                    }
                    (MouseButton::Left, ElementState::Released) => {
                        if let Some(drag) = self.dragging.take() {
                            if drag.moved {
                                self.wobble_vel = 0.4;
                                self.audio
                                    .play_land(self.settings.volume, self.settings.muted);
                                self.save();
                            }
                        }
                        if let Some(window) = &self.window {
                            window.set_cursor(CursorIcon::Grab);
                            window.request_redraw();
                        }
                    }
                    (MouseButton::Right, ElementState::Pressed) => {
                        if self.panel_open {
                            self.panel_open = false;
                            self.save();
                        } else if let Some(window) = &self.window {
                            let window = window.clone();
                            if let Some(platform) = &mut self.platform {
                                platform.show_context_menu(&window);
                            }
                            #[cfg(not(windows))]
                            {
                                self.panel_open = true;
                            }
                        }
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.panel_open {
                    return;
                }
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
                };
                if y.abs() > 0.01 {
                    self.do_flip(y > 0.0);
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let scene = self.scene();
                if let Some(renderer) = &mut self.renderer {
                    if let Err(err) = renderer.render(&scene) {
                        eprintln!("erro de renderização: {err}");
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.update(event_loop);
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("criar event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new();
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("erro no event loop: {err}");
    }
}
