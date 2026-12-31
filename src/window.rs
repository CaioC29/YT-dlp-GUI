//! O tamanho da janela.
//!
//! Ela acompanha a altura do conteúdo até a pessoa escolher outra altura ou maximizar. Aí o app
//! não mexe mais no tamanho e, se sobrar espaço, aumenta tudo por igual (o zoom). O tamanho escolhido
//! é lembrado na próxima vez.

use std::cell::Cell;
use std::time::Duration;

use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::window::{UserAttentionType, Window as NativeWindow};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{ComponentHandle, LogicalSize, Timer, TimerMode};

use crate::settings::WindowSize;
use crate::{MainWindow, STATE, paste_copied_link, redraw_thumbnail, with_window};

/// A altura em que cabe tudo, com a prévia e o painel do download.
const FULL_HEIGHT: f32 = 726.0;

thread_local! {
    /// A última altura que o app deu à janela.
    static FITTED_HEIGHT: Cell<Option<f32>> = const { Cell::new(None) };
}

pub fn connect(window: &MainWindow) {
    #[cfg(windows)]
    use_exe_icon(window);
    window.on_content_height_changed(with_window(window, fit));
    restore(window);

    let weak = window.as_weak();
    let resize_timer = Timer::default();
    window.window().on_winit_window_event(move |_, event| {
        let window = weak.unwrap();
        let later = |action: fn(&MainWindow)| {
            let weak = weak.clone();
            move || action(&weak.unwrap())
        };
        match event {
            // Voltou para a janela: talvez tenha copiado um link no navegador
            WindowEvent::Focused(true) => {
                window.window().with_winit_window(|native| native.request_user_attention(None)); // já viu o aviso
                Timer::single_shot(Duration::from_millis(50), later(paste_copied_link));
            }
            // O zoom é acertado aqui mesmo, antes de a tela ser redesenhada: os temporizadores do
            // Slint ficam parados enquanto a pessoa segura a borda, e o conteúdo só cresceria (de
            // uma vez) quando ela soltasse. O resto pode esperar
            WindowEvent::Resized(size) => {
                let scale = window.window().scale_factor();
                window.set_slides(false);
                update_zoom(&window, LogicalSize::new(size.width as f32 / scale, size.height as f32 / scale));
                resize_timer.start(TimerMode::SingleShot, Duration::from_millis(100), later(settle));
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// A pessoa parou de mudar o tamanho da janela.
fn settle(window: &MainWindow) {
    fit(window);
    redraw_thumbnail(window);
    window.set_slides(is_user_size(window, size(window).height));
    remember(window);
}

/// Avisa que o download terminou, se a pessoa estiver em outra janela: no Windows, o ícone pisca.
pub fn call_attention(window: &MainWindow) {
    let ask = |native: &NativeWindow| native.request_user_attention(Some(UserAttentionType::Informational));
    window.window().with_winit_window(ask);
}

/// Guarda o tamanho da janela para a próxima vez.
fn remember(window: &MainWindow) {
    let native = window.window();
    if native.is_minimized() || native.is_fullscreen() {
        return;
    }
    let current = size(window);
    // Só guarda uma altura em que cabe tudo. Se guardasse uma menor, um esbarrão na borda faria o
    // app abrir para sempre com barra de rolagem
    let height =
        (is_user_size(window, current.height) && current.height >= FULL_HEIGHT).then(|| current.height.round());
    STATE.with_borrow_mut(|state| {
        let old = &state.settings.window;
        let new = if native.is_maximized() {
            WindowSize { maximized: true, ..old.clone() } // o tamanho de antes vale ao desmaximizar
        } else {
            WindowSize { width: current.width.round(), height, maximized: false }
        };
        if *old != new {
            state.settings.window = new;
            state.settings.save();
        }
    });
}

/// Abre a janela com o tamanho da última vez.
fn restore(window: &MainWindow) {
    let saved = STATE.with_borrow(|state| state.settings.window.clone());
    if saved == WindowSize::default() {
        return;
    }
    if saved.height.is_some() {
        FITTED_HEIGHT.set(Some(0.0)); // a altura é da pessoa: o app não mexe nela
    }
    window.window().set_size(LogicalSize::new(saved.width, saved.height.unwrap_or(FULL_HEIGHT)));
    window.window().set_maximized(saved.maximized);
    if saved.maximized {
        return;
    }

    let weak = window.as_weak();
    // A janela só existe (e só dá para saber o tamanho do monitor) depois que o app começa a rodar
    let _ = slint::spawn_local(async move {
        let window = weak.unwrap();
        let Ok(native) = window.window().winit_window().await else { return };
        let Some(height) = saved.height else { return fit(&window) };
        let (Some(monitor), Some(room)) = (native.current_monitor(), room(&native)) else { return };
        // O monitor de agora pode ser menor que o da última vez
        let size = LogicalSize::new(saved.width.min(room.width), height.min(room.height));
        window.window().set_size(size);
        // No centro, para uma janela grande não passar da beirada
        let size = size.to_physical(native.scale_factor() as f32);
        let (corner, screen) = (monitor.position(), monitor.size());
        native.set_outer_position(PhysicalPosition::new(
            corner.x + (screen.width as i32 - size.width as i32) / 2,
            corner.y + (screen.height as i32 - size.height as i32) / 2,
        ));
    });
}

/// O maior tamanho que a janela pode ter no monitor em que está.
fn room(native: &NativeWindow) -> Option<LogicalSize> {
    const TASKBAR_AND_TITLE: f32 = 100.0;
    let size = native.current_monitor()?.size().to_logical::<f32>(native.scale_factor());
    Some(LogicalSize::new(size.width.max(600.0), (size.height - TASKBAR_AND_TITLE).max(420.0)))
}

fn size(window: &MainWindow) -> LogicalSize {
    window.window().size().to_logical(window.window().scale_factor())
}

/// Foi a pessoa que escolheu esta altura? (maximizou, minimizou ou arrastou a borda)
fn is_user_size(window: &MainWindow, height: f32) -> bool {
    let native = window.window();
    native.is_maximized()
        || native.is_fullscreen()
        || native.is_minimized()
        || FITTED_HEIGHT.get().is_some_and(|fitted| (height - fitted).abs() > 2.0)
}

/// Dá à janela a altura do conteúdo, sem passar do monitor.
fn fit(window: &MainWindow) {
    let current = size(window);
    update_zoom(window, current);
    if is_user_size(window, current.height) {
        return;
    }
    let native = window.window();
    let room = native.with_winit_window(room).flatten().unwrap_or(LogicalSize::new(f32::MAX, f32::MAX));
    let height = window.get_content_height().min(room.height);
    if FITTED_HEIGHT.replace(Some(height)).is_none_or(|fitted| (height - fitted).abs() > 2.0) {
        native.set_size(LogicalSize::new(current.width.clamp(600.0, room.width), height));
    }
}

/// Numa janela grande, aumenta tudo por igual, até a coluna quase encher a largura ou a altura.
///
/// Só vale quando foi a pessoa que deu mais espaço à janela. Se valesse também quando é o app que
/// ajusta a altura, um puxaria o outro sem parar.
fn update_zoom(window: &MainWindow, size: LogicalSize) {
    if window.window().is_minimized() {
        return;
    }
    let fills = (size.width / 760.0).min(size.height / FULL_HEIGHT);
    window.set_zoom(if is_user_size(window, size.height) { fills.clamp(1.0, 2.5) } else { 1.0 });
}

/// Usa na janela o ícone que está dentro do .exe (build.rs), que tem um desenho para cada tamanho.
/// O Slint só entrega um de 64 px, e o Windows o deixa serrilhado na barra de título.
#[cfg(windows)]
fn use_exe_icon(window: &MainWindow) {
    use slint::winit_030::winit::dpi::LogicalSize;
    use slint::winit_030::winit::platform::windows::{IconExtWindows, WindowExtWindows};
    use slint::winit_030::winit::window::Icon;

    let weak = window.as_weak();
    // A janela do Windows só existe depois que o app começa a rodar: o `await` espera por ela
    let _ = slint::spawn_local(async move {
        let window = weak.unwrap();
        let Ok(native) = window.window().winit_window().await else { return };
        let scale = native.scale_factor();
        // 1 é o número que o build.rs dá ao ícone dentro do .exe
        let icon = |size: u32| Icon::from_resource(1, Some(LogicalSize::new(size, size).to_physical(scale))).ok();
        native.set_window_icon(icon(16)); // barra de título
        native.set_taskbar_icon(icon(32)); // barra de tarefas e Alt+Tab
    });
}
