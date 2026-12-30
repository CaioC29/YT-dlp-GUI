//! YT-dlp GUI: liga a tela (ui/window.slint) ao yt-dlp (downloader.rs).
//!
//! Migração em andamento (docs/migracao-rust.md): por enquanto, só lê as configurações.
//! Para testes, aceita: YT-dlp-GUI.exe [link] [pasta]

// Sem a janela preta de console no .exe final
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod tools;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;
use slint::{Image, LogicalSize, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use downloader::{Canceller, Event, Outcome, Progress, Request, format_time, is_playlist_only, looks_like_url, shorten};
use tools::{Tools, app_data_dir, find_tools, home_dir};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION"); // a versão que está no Cargo.toml

slint::include_modules!(); // traz a MainWindow, criada a partir do window.slint

/// O que o app precisa lembrar e que não aparece na tela.
struct State {
    tools: Option<Tools>,
    folder: PathBuf,
    running: Option<(Canceller, JoinHandle<()>)>,
    saved: Option<PathBuf>,
    result_url: String, // link do último download
}

fn main() -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    window.set_version(APP_VERSION.into());
    let settings = load_settings();
    let mut args = std::env::args().skip(1);
    if let Some(url) = args.next() {
        window.set_url(url.into());
    }
    let folder = args.next().or_else(|| settings["folder"].as_str().map(String::from));
    let state = Rc::new(RefCell::new(State {
        tools: find_tools(),
        folder: folder.map_or_else(|| home_dir().join("Downloads").join("YT-dlp"), PathBuf::from),
        running: None,
        saved: None,
        result_url: String::new(),
    }));

    apply_settings(&window, &settings);
    window.set_folder(short_path(&state.borrow().folder).into());
    if state.borrow().tools.is_none() {
        show_status(&window, StatusKind::Error, "Faltam ferramentas", "Abra a versão 2.0.0 uma vez: ela baixa o que falta.", 0.0);
    }

    connect_preview(&window, &state);
    connect_download(&window, &state);
    connect_window(&window, &state);
    window.run()
}

// ---------------------------------------------------------------------------
// Configurações (só leitura)
// ---------------------------------------------------------------------------
fn load_settings() -> Value {
    std::fs::read(app_data_dir().join("settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn apply_settings(window: &MainWindow, settings: &Value) {
    let text = |key: &str| settings[key].as_str();
    window.set_audio(text("mode") == Some("Áudio"));
    if let Some(value) = text("video_format") { window.set_video_format(value.into()) }
    if let Some(value) = text("video_quality") { window.set_video_quality(value.into()) }
    if let Some(value) = text("audio_format") { window.set_audio_format(value.into()) }
    if let Some(value) = text("audio_quality") { window.set_audio_quality(value.into()) }
}

// ---------------------------------------------------------------------------
// Prévia
// ---------------------------------------------------------------------------
fn connect_preview(window: &MainWindow, state: &Rc<RefCell<State>>) {
    let timer = Timer::default();
    let sequence = Arc::new(AtomicU64::new(0)); // descarta respostas de prévias antigas
    let weak = window.as_weak();
    let state = state.clone();
    let on_edited = move || {
        let window = weak.unwrap();
        let url = window.get_url().trim().to_string();
        let current = sequence.fetch_add(1, Ordering::SeqCst) + 1;
        timer.stop();

        // Colou outro link depois de um download: o botão "Baixar" volta
        let state = state.borrow();
        if state.running.is_none() && state.tools.is_some() && url != state.result_url {
            window.set_status_visible(false);
        }
        window.set_preview_visible(false);
        let Some(tools) = state.tools.clone().filter(|_| looks_like_url(&url)) else { return };

        // Espera a pessoa parar de digitar antes de buscar a prévia
        let (weak, sequence) = (window.as_weak(), sequence.clone());
        timer.start(TimerMode::SingleShot, Duration::from_millis(600), move || {
            show_preview(&weak.unwrap(), None, "Carregando a prévia…", "", "");
            let (weak, sequence, tools, url) = (weak.clone(), sequence.clone(), tools.clone(), url.clone());
            thread::spawn(move || {
                let result = downloader::fetch_preview(&tools, &url);
                let thumbnail = result.as_ref().ok()
                    .and_then(|preview| preview.thumbnail_url.as_deref())
                    .and_then(downloader::fetch_image)
                    .map(thumbnail_from);
                let _ = weak.upgrade_in_event_loop(move |window| {
                    if sequence.load(Ordering::SeqCst) != current {
                        return; // o link já mudou
                    }
                    match result {
                        Ok(p) => show_preview(&window, thumbnail, &shorten(&p.title, 90), &p.subtitle, &p.tag),
                        Err(error) => show_preview(&window, None, "Não foi possível ler este link", &error, ""),
                    }
                });
            });
        });
    };
    if !window.get_url().is_empty() {
        on_edited(); // link recebido ao abrir
    }
    window.on_url_edited(on_edited);
}

fn show_preview(window: &MainWindow, image: Option<SharedPixelBuffer<Rgba8Pixel>>, title: &str, subtitle: &str, tag: &str) {
    let blank = || round_corners(image::RgbaImage::from_pixel(256, 144, image::Rgba([0x2b, 0x2f, 0x3c, 255])));
    window.set_preview_image(Image::from_rgba8(image.unwrap_or_else(blank)));
    window.set_preview_title(title.into());
    window.set_preview_subtitle(subtitle.into());
    window.set_preview_tag(tag.into());
    window.set_preview_visible(true);
}

/// Recorta para 16:9 e arredonda os cantos (o dobro do tamanho da tela, para ficar nítido).
fn thumbnail_from(image: image::DynamicImage) -> SharedPixelBuffer<Rgba8Pixel> {
    round_corners(image.resize_to_fill(256, 144, image::imageops::FilterType::Lanczos3).to_rgba8())
}

fn round_corners(mut image: image::RgbaImage) -> SharedPixelBuffer<Rgba8Pixel> {
    const RADIUS: f32 = 20.0;
    let (width, height) = image.dimensions();
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        // Distância até o centro da curva do canto mais próximo (0 fora dos cantos)
        let dx = (RADIUS - x).max(x - (width as f32 - RADIUS)).max(0.0);
        let dy = (RADIUS - y).max(y - (height as f32 - RADIUS)).max(0.0);
        pixel[3] = ((RADIUS + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0) * 255.0) as u8;
    }
    SharedPixelBuffer::clone_from_slice(image.as_raw(), width, height)
}

// ---------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------
fn connect_download(window: &MainWindow, state: &Rc<RefCell<State>>) {
    // Os avisos do download chegam de outra thread, e o Rust não deixa ela mexer no State.
    // Então ela só pede à tela para chamar esta função, que roda na thread da tela.
    thread_local!(static ON_FINISHED: RefCell<Option<Box<dyn Fn(Option<PathBuf>)>>> = const { RefCell::new(None) });
    let shared = state.clone();
    ON_FINISHED.set(Some(Box::new(move |saved| {
        let mut state = shared.borrow_mut();
        state.running = None;
        state.saved = saved;
    })));

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_download(move || {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let url = window.get_url().trim().to_string();
        if state.running.is_some() { return }
        let Some(tools) = state.tools.clone() else { return };
        if !looks_like_url(&url) {
            window.set_url_invalid(true);
            let weak = window.as_weak();
            Timer::single_shot(Duration::from_millis(1500), move || weak.unwrap().set_url_invalid(false));
            return;
        }
        state.result_url = url.clone();
        if is_playlist_only(&url) {
            show_status(&window, StatusKind::Error, "Não foi possível baixar", "Esta versão ainda não baixa playlists.", 0.0);
            return;
        }

        let audio = window.get_audio();
        let (format, quality) = if audio {
            (window.get_audio_format(), window.get_audio_quality())
        } else {
            (window.get_video_format(), window.get_video_quality())
        };
        let request = Request { url, audio, format: format.into(), quality: quality.into(), folder: state.folder.clone() };
        let canceller = Canceller::default();
        show_status(&window, StatusKind::Working, "Iniciando…", "Lendo as informações do link. Isso leva alguns segundos.", -1.0);

        let (weak, cancel_from_thread) = (window.as_weak(), canceller.clone());
        let handle = thread::spawn(move || {
            downloader::download(&tools, &request, &cancel_from_thread, |event| {
                let _ = weak.upgrade_in_event_loop(move |window| {
                    if let Some(saved) = show_event(&window, event) {
                        ON_FINISHED.with_borrow(|callback| callback.as_ref().unwrap()(saved));
                    }
                });
            });
        });
        state.running = Some((canceller, handle));
    });

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_cancel(move || {
        if let Some((canceller, _)) = &shared.borrow().running {
            weak.unwrap().set_status_title("Cancelando…".into());
            weak.unwrap().set_status_fraction(-1.0);
            let canceller = canceller.clone();
            thread::spawn(move || canceller.cancel()); // o taskkill demora um pouco: não trava a tela
        }
    });
}

/// Mostra um evento na tela. Quando o download acaba, devolve Some(arquivo salvo, se houver).
fn show_event(window: &MainWindow, event: Event) -> Option<Option<PathBuf>> {
    match event {
        Event::Progress(p) => {
            let fraction = p.fraction.map_or(-1.0, |f| f as f32);
            show_status(window, StatusKind::Working, "Baixando…", &progress_detail(&p), fraction);
            None
        }
        Event::Stage(text) => {
            window.set_status_title(text.into());
            window.set_status_fraction(-1.0);
            None
        }
        Event::Finished(Outcome::Saved(path)) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let folder = short_path(path.parent().unwrap_or(&path));
            show_status(window, StatusKind::Success, "Concluído ✓", &format!("{name}\nSalvo em {folder}"), 1.0);
            Some(Some(path))
        }
        Event::Finished(Outcome::Cancelled) => {
            show_status(window, StatusKind::Cancelled, "Cancelado", "O download foi interrompido.", 0.0);
            Some(None)
        }
        Event::Finished(Outcome::Failed(error)) => {
            show_status(window, StatusKind::Error, "Não foi possível baixar", &error, 0.0);
            Some(None)
        }
    }
}

fn show_status(window: &MainWindow, kind: StatusKind, title: &str, detail: &str, fraction: f32) {
    window.set_status_kind(kind);
    window.set_status_title(title.into());
    window.set_status_detail(detail.into());
    window.set_status_fraction(fraction);
    window.set_status_visible(true);
}

fn progress_detail(p: &Progress) -> String {
    let mut parts = vec![shorten(&p.title, 48)];
    parts.extend(p.speed.map(|speed| format!("{:.1} MB/s", speed / 1024.0 / 1024.0)));
    if p.fraction.is_some_and(|fraction| fraction < 1.0) {
        parts.extend(p.eta.map(|eta| format!("{} restantes", format_time(eta))));
    }
    parts.retain(|part| !part.is_empty());
    parts.join("  ·  ")
}

// ---------------------------------------------------------------------------
// Janela, pasta e fim
// ---------------------------------------------------------------------------
fn connect_window(window: &MainWindow, state: &Rc<RefCell<State>>) {
    let weak = window.as_weak();
    window.on_content_height_changed(move |height| {
        let window = weak.unwrap();
        let width = window.window().size().to_logical(window.window().scale_factor()).width;
        window.window().set_size(LogicalSize::new(width.max(600.0), height));
    });

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_choose_folder(move || {
        let start = shared.borrow().folder.clone();
        if let Some(folder) = rfd::FileDialog::new().set_directory(start).pick_folder() {
            weak.unwrap().set_folder(short_path(&folder).into());
            shared.borrow_mut().folder = folder;
        }
    });

    let weak = window.as_weak();
    window.on_back(move || weak.unwrap().set_status_visible(false));

    let weak = window.as_weak();
    let shared = state.clone();
    window.on_download_another(move || {
        let window = weak.unwrap();
        window.set_status_visible(false);
        if window.get_url().trim() == shared.borrow().result_url {
            window.set_url("".into());
            window.invoke_url_edited();
        }
    });

    let shared = state.clone();
    window.on_open_result(move || {
        if let Some(path) = &shared.borrow().saved {
            reveal_file(path);
        }
    });

    let shared = state.clone();
    window.window().on_close_requested(move || {
        if shared.borrow().running.is_none() {
            return slint::CloseRequestResponse::HideWindow;
        }
        let answer = rfd::MessageDialog::new()
            .set_title("Download em andamento")
            .set_description("Um download está em andamento. Cancelar e sair?")
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if answer != rfd::MessageDialogResult::Yes {
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        // take() tira o download do State: assim ele não fica emprestado durante a espera
        let running = shared.borrow_mut().running.take();
        if let Some((canceller, handle)) = running {
            canceller.cancel();
            let _ = handle.join(); // dá tempo de apagar os arquivos incompletos
        }
        slint::CloseRequestResponse::HideWindow
    });
}

/// Troca a pasta do usuário por ~ para o caminho caber na tela.
fn short_path(path: &Path) -> String {
    match path.strip_prefix(home_dir()) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

/// Abre a pasta já com o arquivo selecionado (quando o sistema permite).
fn reveal_file(path: &Path) {
    let mut command;
    if cfg!(windows) {
        command = std::process::Command::new("explorer");
        command.arg("/select,").arg(path);
    } else if cfg!(target_os = "macos") {
        command = std::process::Command::new("open");
        command.arg("-R").arg(path);
    } else {
        command = std::process::Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
    }
    let _ = command.spawn();
}
