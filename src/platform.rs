//! Integração com o sistema operacional: ícone na bandeja, menu de
//! contexto (botão direito), detecção de outro app em tela cheia,
//! autostart e notificação discreta.
//!
//! Windows é a plataforma alvo; nos demais sistemas tudo é stub (compila e
//! testa no Linux, sem efeito). O menu da bandeja e o menu de contexto são
//! o MESMO `muda::Menu` (clone compartilhado via Rc interno), então textos
//! e marcas ficam sempre em sincronia.

/// Ação escolhida pelo usuário no menu (bandeja ou botão direito).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    PauseResume,
    Restart,
    Skip,
    Reset,
    ToggleMute,
    OpenSettings,
    ToggleAlwaysOnTop,
    Quit,
}

/// Estado refletido nos textos/marcas do menu.
#[derive(Clone, Debug, Default)]
pub struct MenuState {
    /// Linha informativa, ex.: "Próxima: Pausa curta".
    pub header_next: String,
    /// Linha informativa, ex.: "Blocos concluídos: 1".
    pub header_blocks: String,
    pub paused: bool,
    pub muted: bool,
    pub always_on_top: bool,
}

// IDs estáveis dos itens clicáveis (os cabeçalhos desabilitados não geram
// evento, mas ganham ID mesmo assim para depuração). Fora do Windows só os
// testes os usam.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_PAUSE: &str = "ampulheta.pause_resume";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_RESTART: &str = "ampulheta.restart";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_SKIP: &str = "ampulheta.skip";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_RESET: &str = "ampulheta.reset";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_MUTE: &str = "ampulheta.toggle_mute";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_SETTINGS: &str = "ampulheta.settings";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_ALWAYS_ON_TOP: &str = "ampulheta.always_on_top";
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const ID_QUIT: &str = "ampulheta.quit";

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn action_for_id(id: &str) -> Option<MenuAction> {
    Some(match id {
        ID_PAUSE => MenuAction::PauseResume,
        ID_RESTART => MenuAction::Restart,
        ID_SKIP => MenuAction::Skip,
        ID_RESET => MenuAction::Reset,
        ID_MUTE => MenuAction::ToggleMute,
        ID_SETTINGS => MenuAction::OpenSettings,
        ID_ALWAYS_ON_TOP => MenuAction::ToggleAlwaysOnTop,
        ID_QUIT => MenuAction::Quit,
        _ => return None,
    })
}

/// Ícone da bandeja gerado proceduralmente: ampulheta dourada/marrom sobre
/// transparente, 32x32 RGBA, supersampling 4x4 para bordas suaves.
/// Nenhum asset externo.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn tray_icon_rgba() -> Vec<u8> {
    const SIZE: usize = 32;
    const SS: usize = 4; // amostras por eixo
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut acc = [0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    // Coordenadas normalizadas -1..1, y para cima.
                    let nx = ((x * SS + sx) as f32 + 0.5) / (SIZE * SS) as f32 * 2.0 - 1.0;
                    let ny = 1.0 - ((y * SS + sy) as f32 + 0.5) / (SIZE * SS) as f32 * 2.0;
                    let c = hourglass_pixel(nx, ny);
                    // Acumula pré-multiplicado para a média não escurecer.
                    acc[0] += c[0] * c[3];
                    acc[1] += c[1] * c[3];
                    acc[2] += c[2] * c[3];
                    acc[3] += c[3];
                }
            }
            let n = (SS * SS) as f32;
            let alpha = acc[3] / n;
            let i = (y * SIZE + x) * 4;
            if alpha > 0.0 {
                rgba[i] = (acc[0] / n / alpha * 255.0).round() as u8;
                rgba[i + 1] = (acc[1] / n / alpha * 255.0).round() as u8;
                rgba[i + 2] = (acc[2] / n / alpha * 255.0).round() as u8;
                rgba[i + 3] = (alpha * 255.0).round() as u8;
            }
        }
    }
    rgba
}

/// Cor RGBA (0..1) da ampulheta no ponto normalizado (x, y), y para cima.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn hourglass_pixel(x: f32, y: f32) -> [f32; 4] {
    const WOOD_DARK: [f32; 4] = [0.32, 0.19, 0.10, 1.0];
    const WOOD: [f32; 4] = [0.45, 0.28, 0.15, 1.0];
    const BRASS: [f32; 4] = [0.72, 0.53, 0.20, 1.0];
    const SAND: [f32; 4] = [0.93, 0.72, 0.30, 1.0];
    const SAND_DARK: [f32; 4] = [0.80, 0.58, 0.20, 1.0];
    const GLASS_EDGE: [f32; 4] = [0.75, 0.85, 0.90, 0.85];
    const GLASS_FILL: [f32; 4] = [0.80, 0.90, 0.95, 0.16];
    const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 0.0];

    let ax = x.abs();
    let ay = y.abs();

    // Tampas de madeira (topo e base), com filete de latão.
    if ax < 0.80 && (0.78..0.96).contains(&ay) {
        if ay > 0.90 {
            return WOOD_DARK;
        }
        if ay < 0.82 {
            return BRASS;
        }
        return WOOD;
    }
    // Pilares laterais.
    if (0.62..0.72).contains(&ax) && ay < 0.80 {
        return if ax < 0.65 { WOOD } else { WOOD_DARK };
    }

    // Bulbos de vidro: meia-largura cresce do gargalo (ay=0) às tampas.
    if ay < 0.78 {
        let half = 0.10 + 0.48 * (ay / 0.78);
        if ax < half {
            // Areia no bulbo de cima: superfície plana, funil no gargalo.
            if y > 0.16 && y < 0.62 && ax < half - 0.07 {
                return if y > 0.56 { SAND } else { SAND_DARK };
            }
            // Fio de areia caindo.
            if ax < 0.028 && (-0.52..0.18).contains(&y) {
                return SAND;
            }
            // Monte de areia no bulbo de baixo.
            if y < -0.34 && y > -0.74 {
                let pile_half = 0.04 + 0.40 * ((-y - 0.34) / 0.40);
                if ax < pile_half.min(half - 0.05) {
                    return if ax < pile_half * 0.5 {
                        SAND
                    } else {
                        SAND_DARK
                    };
                }
            }
            // Borda do vidro vs. interior translúcido.
            if ax > half - 0.055 {
                return GLASS_EDGE;
            }
            return GLASS_FILL;
        }
    }
    CLEAR
}

/// Fachada de plataforma. No Windows cria o ícone na bandeja com o menu;
/// nos demais sistemas é um stub sem efeito.
pub struct Platform {
    #[cfg(target_os = "windows")]
    inner: win::WinPlatform,
}

impl Platform {
    pub fn new(window: &winit::window::Window) -> Self {
        #[cfg(target_os = "windows")]
        {
            Self {
                inner: win::WinPlatform::new(window),
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = window;
            Self {}
        }
    }

    /// Atualiza textos e marcas do menu da bandeja e do menu de contexto.
    pub fn set_menu_state(&mut self, state: &MenuState) {
        #[cfg(target_os = "windows")]
        self.inner.set_menu_state(state);
        #[cfg(not(target_os = "windows"))]
        let _ = state;
    }

    /// Drena eventos de menu sem bloquear; devolve no máximo uma ação por
    /// chamada (chame em loop até `None` se quiser esvaziar a fila).
    pub fn poll_action(&mut self) -> Option<MenuAction> {
        #[cfg(target_os = "windows")]
        {
            self.inner.poll_action()
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }

    /// Menu do botão direito na posição do cursor.
    ///
    /// No Windows a chamada é modal (TrackPopupMenu por baixo do muda):
    /// bloqueia até o usuário escolher ou dispensar, e a escolha chega
    /// depois por [`Platform::poll_action`].
    pub fn show_context_menu(&mut self, window: &winit::window::Window) {
        #[cfg(target_os = "windows")]
        self.inner.show_context_menu(window);
        #[cfg(not(target_os = "windows"))]
        let _ = window;
    }

    /// Outro aplicativo em tela cheia cobrindo o monitor inteiro?
    pub fn other_app_fullscreen(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.inner.other_app_fullscreen()
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }

    /// Liga/desliga iniciar com o Windows (HKCU\...\Run).
    pub fn set_autostart(&self, enabled: bool) {
        #[cfg(target_os = "windows")]
        self.inner.set_autostart(enabled);
        #[cfg(not(target_os = "windows"))]
        let _ = enabled;
    }

    /// Notificação discreta (balão da bandeja / toast do Windows).
    pub fn notify(&self, title: &str, body: &str) {
        #[cfg(target_os = "windows")]
        self.inner.notify(title, body);
        #[cfg(not(target_os = "windows"))]
        let _ = (title, body);
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::{
        action_for_id, tray_icon_rgba, MenuAction, MenuState, ID_ALWAYS_ON_TOP, ID_MUTE, ID_PAUSE,
        ID_QUIT, ID_RESET, ID_RESTART, ID_SETTINGS, ID_SKIP,
    };
    use muda::{CheckMenuItem, ContextMenu, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use std::sync::atomic::{AtomicU32, Ordering};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowLongPtrW,
        GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, GWL_STYLE, WS_CAPTION,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    fn hwnd_of(window: &winit::window::Window) -> Option<isize> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }

    /// O muda trata `&` como mnemônico; texto vindo de fora precisa escapar.
    fn escape_mnemonic(text: &str) -> String {
        text.replace('&', "&&")
    }

    pub struct WinPlatform {
        // Mantido vivo: dropar o TrayIcon remove o ícone da bandeja.
        tray: Option<TrayIcon>,
        menu: Menu,
        header_next: MenuItem,
        header_blocks: MenuItem,
        pause_item: MenuItem,
        mute_item: CheckMenuItem,
        always_on_top_item: CheckMenuItem,
        hwnd: isize,
    }

    impl WinPlatform {
        pub fn new(window: &winit::window::Window) -> Self {
            let header_next = MenuItem::with_id("ampulheta.header_next", "Próxima: —", false, None);
            let header_blocks = MenuItem::with_id(
                "ampulheta.header_blocks",
                "Blocos concluídos: 0",
                false,
                None,
            );
            let pause_item = MenuItem::with_id(ID_PAUSE, "Pausar", true, None);
            let restart_item = MenuItem::with_id(ID_RESTART, "Reiniciar fase", true, None);
            let skip_item = MenuItem::with_id(ID_SKIP, "Pular fase", true, None);
            let reset_item = MenuItem::with_id(ID_RESET, "Zerar ciclo", true, None);
            let mute_item = CheckMenuItem::with_id(ID_MUTE, "Som ligado", true, true, None);
            let settings_item = MenuItem::with_id(ID_SETTINGS, "Configurações", true, None);
            let always_on_top_item =
                CheckMenuItem::with_id(ID_ALWAYS_ON_TOP, "Sempre no topo", true, true, None);
            let quit_item = MenuItem::with_id(ID_QUIT, "Fechar", true, None);

            let menu = Menu::new();
            // Separadores precisam viver tanto quanto o menu: o muda guarda
            // os filhos internamente ao anexar, então temporários bastam.
            let sep1 = PredefinedMenuItem::separator();
            let sep2 = PredefinedMenuItem::separator();
            let sep3 = PredefinedMenuItem::separator();
            let _ = menu.append_items(&[
                &header_next,
                &header_blocks,
                &sep1,
                &pause_item,
                &restart_item,
                &skip_item,
                &reset_item,
                &sep2,
                &mute_item,
                &settings_item,
                &always_on_top_item,
                &sep3,
                &quit_item,
            ]);

            // Mesmo Menu (clone compartilhado) na bandeja e no contexto.
            let tray = Icon::from_rgba(tray_icon_rgba(), 32, 32)
                .ok()
                .and_then(|icon| {
                    TrayIconBuilder::new()
                        .with_menu(Box::new(menu.clone()))
                        .with_icon(icon)
                        .with_tooltip("Ampulheta Pomodoro")
                        .build()
                        .ok()
                });

            Self {
                tray,
                menu,
                header_next,
                header_blocks,
                pause_item,
                mute_item,
                always_on_top_item,
                hwnd: hwnd_of(window).unwrap_or(0),
            }
        }

        pub fn set_menu_state(&mut self, state: &MenuState) {
            self.header_next
                .set_text(escape_mnemonic(&state.header_next));
            self.header_blocks
                .set_text(escape_mnemonic(&state.header_blocks));
            self.pause_item
                .set_text(if state.paused { "Retomar" } else { "Pausar" });
            self.mute_item.set_text(if state.muted {
                "Som desligado"
            } else {
                "Som ligado"
            });
            self.mute_item.set_checked(!state.muted);
            self.always_on_top_item.set_checked(state.always_on_top);
            if let Some(tray) = &self.tray {
                let _ =
                    tray.set_tooltip(Some(format!("Ampulheta Pomodoro — {}", state.header_next)));
            }
        }

        pub fn poll_action(&mut self) -> Option<MenuAction> {
            // Drena até achar uma ação conhecida (ids estranhos, ex. de
            // cabeçalhos, são descartados) sem nunca bloquear.
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if let Some(action) = action_for_id(event.id.as_ref()) {
                    return Some(action);
                }
            }
            None
        }

        pub fn show_context_menu(&mut self, window: &winit::window::Window) {
            let hwnd = hwnd_of(window).unwrap_or(self.hwnd);
            if hwnd != 0 {
                // SAFETY: hwnd vem da janela viva do winit (ou foi guardado
                // dela na criação). Posição None = posição do cursor.
                unsafe {
                    self.menu.show_context_menu_for_hwnd(hwnd, None);
                }
            }
        }

        /// Heurística de tela cheia alheia:
        /// - janela em primeiro plano visível, de outro processo (não a
        ///   nossa), que não seja a área de trabalho (Progman/WorkerW,
        ///   desktop/shell) nem a barra de tarefas (Shell_TrayWnd);
        /// - sem barra de título (WS_CAPTION): janela maximizada comum tem
        ///   caption e retângulo igual à área de trabalho, não ao monitor;
        ///   jogo/vídeo em tela cheia (exclusiva ou borderless) não tem;
        /// - retângulo da janela cobrindo o retângulo inteiro do monitor
        ///   onde ela está (tolerância de 2 px para arredondamentos).
        ///   Limite conhecido: app borderless maximizado manualmente sobre o
        ///   monitor inteiro, sem caption, conta como tela cheia — que é
        ///   justamente o comportamento desejado para esconder a ampulheta.
        pub fn other_app_fullscreen(&self) -> bool {
            unsafe {
                let fg = GetForegroundWindow();
                if fg.is_null() || fg as isize == self.hwnd {
                    return false;
                }
                if IsWindowVisible(fg) == 0 {
                    return false;
                }
                if fg == GetDesktopWindow() || fg == GetShellWindow() {
                    return false;
                }
                let mut pid: u32 = 0;
                GetWindowThreadProcessId(fg, &mut pid);
                if pid == std::process::id() {
                    return false;
                }
                let mut class_buf = [0u16; 64];
                let class_len = GetClassNameW(fg, class_buf.as_mut_ptr(), class_buf.len() as i32);
                if class_len > 0 {
                    let class = String::from_utf16_lossy(&class_buf[..class_len as usize]);
                    if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
                        return false;
                    }
                }
                let style = GetWindowLongPtrW(fg, GWL_STYLE);
                if style & WS_CAPTION as isize != 0 {
                    return false;
                }
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(fg, &mut rect) == 0 {
                    return false;
                }
                let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
                if monitor.is_null() {
                    return false;
                }
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    rcMonitor: RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    },
                    rcWork: RECT {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    },
                    dwFlags: 0,
                };
                if GetMonitorInfoW(monitor, &mut info) == 0 {
                    return false;
                }
                const TOL: i32 = 2;
                let m = info.rcMonitor;
                rect.left <= m.left + TOL
                    && rect.top <= m.top + TOL
                    && rect.right >= m.right - TOL
                    && rect.bottom >= m.bottom - TOL
            }
        }

        pub fn set_autostart(&self, enabled: bool) {
            const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
            const VALUE_NAME: &str = "AmpulhetaPomodoro";
            // Erros de registro são ignorados: autostart é conveniência,
            // nunca motivo para derrubar o app.
            if enabled {
                if let Ok(exe) = std::env::current_exe() {
                    if let Ok((key, _)) = winreg::HKCU.create_subkey(RUN_KEY) {
                        let _ = key.set_value(VALUE_NAME, &format!("\"{}\"", exe.display()));
                    }
                }
            } else if let Ok(key) = winreg::HKCU.open_subkey(RUN_KEY) {
                let _ = key.delete_value(VALUE_NAME);
            }
        }

        pub fn notify(&self, title: &str, body: &str) {
            if self.hwnd == 0 {
                return;
            }
            notify::show(self.hwnd as HWND, title, body);
        }
    }

    /// Notificação via Shell_NotifyIconW (balão/toast).
    ///
    /// O Cargo.toml não habilita a feature `Win32_UI_Shell` do windows-sys,
    /// então a struct e a função são declaradas aqui com o layout exato do
    /// NOTIFYICONDATAW de 64 bits (conferido nos fontes do windows-sys
    /// 0.101). Se a feature for adicionada um dia, trocar pela API oficial.
    ///
    /// Usamos um ícone próprio temporário (uID fixo, janela principal),
    /// porque o tray-icon não expõe o uID interno do ícone dele. O ícone
    /// some sozinho após alguns segundos; uma nova notificação renova o
    /// prazo em vez de empilhar ícones.
    mod notify {
        use super::{tray_icon_rgba, AtomicU32, Ordering, HWND};
        use std::sync::OnceLock;
        use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

        const NIM_ADD: u32 = 0x0000_0000;
        const NIM_MODIFY: u32 = 0x0000_0001;
        const NIM_DELETE: u32 = 0x0000_0002;
        const NIF_ICON: u32 = 0x0000_0002;
        const NIF_TIP: u32 = 0x0000_0004;
        const NIF_INFO: u32 = 0x0000_0010;
        const NIIF_INFO: u32 = 0x0000_0001;
        const NOTIFY_UID: u32 = 0xA990_0001;

        #[repr(C)]
        struct NotifyIconDataW {
            cb_size: u32,
            hwnd: HWND,
            uid: u32,
            flags: u32,
            callback_message: u32,
            icon: HICON,
            tip: [u16; 128],
            state: u32,
            state_mask: u32,
            info: [u16; 256],
            timeout_or_version: u32,
            info_title: [u16; 64],
            info_flags: u32,
            guid_item: [u8; 16],
            balloon_icon: HICON,
        }

        #[link(name = "shell32")]
        extern "system" {
            fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
        }

        static GENERATION: AtomicU32 = AtomicU32::new(0);
        static ICON: OnceLock<usize> = OnceLock::new();

        fn copy_wide(dst: &mut [u16], text: &str) {
            let mut i = 0;
            for unit in text.encode_utf16() {
                if i + 1 >= dst.len() {
                    break;
                }
                dst[i] = unit;
                i += 1;
            }
            dst[i] = 0;
        }

        /// HICON criado uma vez a partir do mesmo RGBA procedural da
        /// bandeja; vive pelo processo inteiro (um único handle).
        fn icon_handle() -> HICON {
            let raw = *ICON.get_or_init(|| unsafe {
                let rgba = tray_icon_rgba();
                // CreateBitmap espera BGRA para 32 bpp.
                let mut bgra = Vec::with_capacity(rgba.len());
                for px in rgba.chunks_exact(4) {
                    bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
                let color = CreateBitmap(32, 32, 1, 32, bgra.as_ptr().cast());
                let mask_bits = [0u8; 32 * 4];
                let mask = CreateBitmap(32, 32, 1, 1, mask_bits.as_ptr().cast());
                if color.is_null() || mask.is_null() {
                    if !color.is_null() {
                        DeleteObject(color);
                    }
                    if !mask.is_null() {
                        DeleteObject(mask);
                    }
                    return 0;
                }
                let info = ICONINFO {
                    fIcon: 1,
                    xHotspot: 0,
                    yHotspot: 0,
                    hbmMask: mask,
                    hbmColor: color,
                };
                let icon = CreateIconIndirect(&info);
                // CreateIconIndirect copia os bitmaps.
                DeleteObject(color);
                DeleteObject(mask);
                icon as usize
            });
            raw as HICON
        }

        pub fn show(hwnd: HWND, title: &str, body: &str) {
            let mut data = NotifyIconDataW {
                cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
                hwnd,
                uid: NOTIFY_UID,
                flags: NIF_INFO | NIF_TIP | NIF_ICON,
                callback_message: 0,
                icon: icon_handle(),
                tip: [0; 128],
                state: 0,
                state_mask: 0,
                info: [0; 256],
                timeout_or_version: 0,
                info_title: [0; 64],
                info_flags: NIIF_INFO,
                guid_item: [0; 16],
                balloon_icon: std::ptr::null_mut(),
            };
            copy_wide(&mut data.tip, "Ampulheta Pomodoro");
            copy_wide(&mut data.info_title, title);
            copy_wide(&mut data.info, body);

            let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
            unsafe {
                // Se o ícone temporário ainda existe, só atualiza o balão.
                if Shell_NotifyIconW(NIM_MODIFY, &data) == 0 {
                    Shell_NotifyIconW(NIM_ADD, &data);
                }
            }
            // Remove o ícone temporário depois que o balão some, a menos
            // que outra notificação tenha renovado o prazo.
            let hwnd_raw = hwnd as usize;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(8));
                if GENERATION.load(Ordering::SeqCst) != generation {
                    return;
                }
                let data = NotifyIconDataW {
                    cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
                    hwnd: hwnd_raw as HWND,
                    uid: NOTIFY_UID,
                    flags: 0,
                    callback_message: 0,
                    icon: std::ptr::null_mut(),
                    tip: [0; 128],
                    state: 0,
                    state_mask: 0,
                    info: [0; 256],
                    timeout_or_version: 0,
                    info_title: [0; 64],
                    info_flags: 0,
                    guid_item: [0; 16],
                    balloon_icon: std::ptr::null_mut(),
                };
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &data);
                }
            });
            // O HICON é único e reutilizado; nunca é destruído.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_32x32_rgba_with_visible_pixels() {
        let rgba = tray_icon_rgba();
        assert_eq!(rgba.len(), 32 * 32 * 4);
        let visible = rgba.chunks_exact(4).filter(|px| px[3] > 128).count();
        assert!(visible > 200, "ícone quase vazio: {visible} px");
        // Cantos transparentes.
        assert_eq!(rgba[3], 0);
        // Existe areia dourada (R alto, B baixo, opaco).
        assert!(rgba
            .chunks_exact(4)
            .any(|px| px[0] > 200 && px[2] < 120 && px[3] > 200));
    }

    #[test]
    fn every_action_id_maps_back() {
        for (id, action) in [
            (ID_PAUSE, MenuAction::PauseResume),
            (ID_RESTART, MenuAction::Restart),
            (ID_SKIP, MenuAction::Skip),
            (ID_RESET, MenuAction::Reset),
            (ID_MUTE, MenuAction::ToggleMute),
            (ID_SETTINGS, MenuAction::OpenSettings),
            (ID_ALWAYS_ON_TOP, MenuAction::ToggleAlwaysOnTop),
            (ID_QUIT, MenuAction::Quit),
        ] {
            assert_eq!(action_for_id(id), Some(action));
        }
        assert_eq!(action_for_id("ampulheta.header_next"), None);
        assert_eq!(action_for_id(""), None);
    }
}
