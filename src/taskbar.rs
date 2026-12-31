//! O andamento do download no ícone da barra de tarefas (só no Windows).

use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TaskbarList,
};

use crate::{MainWindow, StatusKind};

/// Repete no ícone o que o painel do download mostra.
pub fn show_progress(window: &MainWindow) {
    let fraction = window.get_fraction();
    let (state, fraction) = match window.get_status_kind() {
        _ if !window.get_status_visible() => (TBPF_NOPROGRESS, None),
        StatusKind::Working if fraction >= 0.0 => (TBPF_NORMAL, Some(fraction)),
        StatusKind::Working => (TBPF_INDETERMINATE, None),
        StatusKind::Error => (TBPF_ERROR, Some(1.0)), // vermelha e cheia
        _ => (TBPF_NOPROGRESS, None),
    };
    let draw = |hwnd| {
        // `unsafe`: funções do próprio Windows, que o Rust não tem como conferir
        unsafe {
            let taskbar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            taskbar.HrInit()?;
            taskbar.SetProgressState(hwnd, state)?;
            match fraction {
                Some(fraction) => taskbar.SetProgressValue(hwnd, (fraction * 1000.0) as u64, 1000),
                None => Ok(()),
            }
        }
    };
    window.window().with_winit_window(|native| {
        if let Ok(RawWindowHandle::Win32(handle)) = native.window_handle().map(|handle| handle.as_raw()) {
            let _: windows::core::Result<()> = draw(HWND(handle.hwnd.get() as _)); // sem a barrinha, o app funciona igual
        }
    });
}
