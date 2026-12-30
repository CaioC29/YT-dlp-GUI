//! YT-dlp GUI: liga a tela (ui/window.slint) ao yt-dlp (downloader.rs).
//!
//! Migração em andamento (docs/migracao-rust.md): as escolhas da tela ainda não são salvas.
//! Para testes, aceita: YT-dlp-GUI.exe [link] [pasta]

// Sem a janela preta de console no .exe final
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod settings;
mod tools;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use slint::{Image, LogicalSize, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use downloader::{Canceller, Event, Outcome, Progress, Request, format_time, is_playlist_only, looks_like_url, shorten};
use settings::Settings;
use tools::{Tools, home_dir};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION"); // a versão que está no Cargo.toml

slint::include_modules!(); // traz a MainWindow, criada a partir do window.slint

/// O que o app precisa lembrar e que não aparece na tela.
#[derive(Default)]
struct State {
    tools: Option<Tools>,
    settings: Settings,
    folder: PathBuf, // onde salvar os downloads
    running: Option<(Canceller, JoinHandle<()>)>,
    saved: Option<PathBuf>,
    result_url: String, // link do último download
    preview_number: u64, // descarta respostas de prévias antigas
}

// O estado só existe na thread da tela. As outras threads nunca mexem nele: elas pedem para a
// tela rodar um trecho de código (upgrade_in_event_loop), e esse trecho usa o STATE.
//
// Uso: STATE.with_borrow(|state| ...) para ler e STATE.with_borrow_mut(|state| ...) para mudar.
// Dentro dos parênteses, não abra janelas nem chame funções que também usem o STATE: o Rust
// fecha o app se o mesmo dado for emprestado duas vezes.
thread_local!(static STATE: RefCell<State> = RefCell::default());

fn main() -> Result<(), slint::PlatformError> {
    let window = MainWindow::new()?;
    window.set_version(APP_VERSION.into());

    let settings = settings::load();
    let mut args = std::env::args().skip(1);
    if let Some(url) = args.next() {
        window.set_url(url.into());
    }
    // A pasta recebida ao abrir vale só desta vez: não entra nas configurações
    let folder = args.next().map_or_else(|| settings.folder.clone(), PathBuf::from);
    show_settings(&window, &settings);
    window.set_folder(short_path(&folder).into());
    STATE.with_borrow_mut(|state| {
        state.settings = settings;
        state.folder = folder;
    });

    connect_preview(&window);
    connect_download(&window);
    connect_window(&window);
    start_setup(&window);
    window.run()
}

// ---------------------------------------------------------------------------
// Preparação (primeira execução e atualização diária)
// ---------------------------------------------------------------------------
fn start_setup(window: &MainWindow) {
    const FIRST_TIME: &str = "Isso só acontece na primeira vez que o app é aberto.";
    show_status(window, StatusKind::Working, "Preparando o app…", "Verificando os componentes necessários.", -1.0);
    let last_update_check = STATE.with_borrow(|state| state.settings.last_update_check.clone());
    let weak = window.as_weak();

    thread::spawn(move || {
        let show = |title: &str, detail: &'static str, fraction: Option<f64>| {
            let title = title.to_string();
            let _ = weak.upgrade_in_event_loop(move |window| {
                show_status(&window, StatusKind::Working, &title, detail, fraction.map_or(-1.0, |f| f as f32));
            });
        };
        let result = tools::ensure_tools(&|title, fraction| show(title, FIRST_TIME, fraction));

        // O yt-dlp é atualizado uma vez por dia: o YouTube muda sempre, e versões antigas param
        let today = chrono::Local::now().date_naive().to_string();
        let mut updated = false;
        if let Ok(tools) = &result && last_update_check != today {
            show("Verificando atualizações do yt-dlp…", "Isso acontece uma vez por dia.", None);
            updated = tools::update_ytdlp(&tools.ytdlp);
        }

        let _ = weak.upgrade_in_event_loop(move |window| match result {
            Ok(tools) => {
                STATE.with_borrow_mut(|state| {
                    state.tools = Some(tools);
                    if updated {
                        state.settings.last_update_check = today;
                        settings::save(&state.settings);
                    }
                });
                window.set_ready(true);
                window.set_status_visible(false);
                window.invoke_url_edited(); // se já há um link, busca a prévia
            }
            Err(error) => {
                let detail = format!("Verifique sua conexão com a internet e tente de novo.\n({error})");
                show_status(&window, StatusKind::Error, "Não foi possível preparar o app", &detail, 0.0);
            }
        });
    });
}

fn show_settings(window: &MainWindow, settings: &Settings) {
    window.set_audio(settings.mode == "Áudio");
    window.set_video_format(settings.video_format.as_str().into());
    window.set_video_quality(settings.video_quality.as_str().into());
    window.set_audio_format(settings.audio_format.as_str().into());
    window.set_audio_quality(settings.audio_quality.as_str().into());
}

// ---------------------------------------------------------------------------
// Prévia
// ---------------------------------------------------------------------------
fn connect_preview(window: &MainWindow) {
    let timer = Timer::default();
    let weak = window.as_weak();
    window.on_url_edited(move || {
        let window = weak.unwrap();
        let url = window.get_url().trim().to_string();
        timer.stop();
        window.set_preview_visible(false);

        let (tools, number, new_link) = STATE.with_borrow_mut(|state| {
            state.preview_number += 1;
            let new_link = state.running.is_none() && url != state.result_url;
            (state.tools.clone(), state.preview_number, new_link)
        });
        let Some(tools) = tools else { return }; // o app ainda está se preparando
        if new_link {
            window.set_status_visible(false); // colou outro link: o botão "Baixar" volta
        }
        if !looks_like_url(&url) {
            return;
        }
        // Espera a pessoa parar de digitar antes de buscar a prévia
        timer.start(TimerMode::SingleShot, Duration::from_millis(600), move || {
            load_preview(&window, tools.clone(), url.clone(), number);
        });
    });
}

fn load_preview(window: &MainWindow, tools: Tools, url: String, number: u64) {
    show_preview(window, None, "Carregando a prévia…", "", "");
    let weak = window.as_weak();
    thread::spawn(move || {
        let result = downloader::fetch_preview(&tools, &url);
        let image_url = result.as_ref().ok().and_then(|preview| preview.thumbnail_url.as_deref());
        let image = image_url.and_then(downloader::fetch_image).map(thumbnail_from);
        let _ = weak.upgrade_in_event_loop(move |window| {
            if STATE.with_borrow(|state| state.preview_number) != number {
                return; // o link já mudou
            }
            match result {
                Ok(p) => show_preview(&window, image, &shorten(&p.title, 90), &p.subtitle, &p.tag),
                Err(error) => show_preview(&window, None, "Não foi possível ler este link", &error, ""),
            }
        });
    });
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
fn connect_download(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_download(move || {
        let window = weak.unwrap();
        let url = window.get_url().trim().to_string();
        if STATE.with_borrow(|state| state.running.is_some()) {
            return;
        }
        let Some(tools) = STATE.with_borrow(|state| state.tools.clone()) else {
            // A preparação falhou e a pessoa clicou em "Tentar de novo"
            if window.get_status_kind() == StatusKind::Error {
                start_setup(&window);
            }
            return;
        };
        if !looks_like_url(&url) {
            window.set_url_invalid(true);
            Timer::single_shot(Duration::from_millis(1500), move || window.set_url_invalid(false));
            return;
        }
        STATE.with_borrow_mut(|state| state.result_url = url.clone());
        if is_playlist_only(&url) {
            show_status(&window, StatusKind::Error, "Não foi possível baixar", "Esta versão ainda não baixa playlists.", 0.0);
            return;
        }
        start_download(&window, tools, url);
    });

    let weak = window.as_weak();
    window.on_cancel(move || {
        let canceller = STATE.with_borrow(|state| state.running.as_ref().map(|(canceller, _)| canceller.clone()));
        if let Some(canceller) = canceller {
            let window = weak.unwrap();
            window.set_status_title("Cancelando…".into());
            window.set_status_fraction(-1.0);
            thread::spawn(move || canceller.cancel()); // demora um pouco: não trava a tela
        }
    });
}

fn start_download(window: &MainWindow, tools: Tools, url: String) {
    let audio = window.get_audio();
    let (format, quality) = if audio {
        (window.get_audio_format(), window.get_audio_quality())
    } else {
        (window.get_video_format(), window.get_video_quality())
    };
    let folder = STATE.with_borrow(|state| state.folder.clone());
    let request = Request { url, audio, format: format.into(), quality: quality.into(), folder };
    show_status(window, StatusKind::Working, "Iniciando…", "Lendo as informações do link. Isso leva alguns segundos.", -1.0);

    let canceller = Canceller::default();
    let (weak, thread_canceller) = (window.as_weak(), canceller.clone());
    let handle = thread::spawn(move || {
        downloader::download(&tools, &request, &thread_canceller, |event| {
            let _ = weak.upgrade_in_event_loop(move |window| show_event(&window, event));
        });
    });
    STATE.with_borrow_mut(|state| state.running = Some((canceller, handle)));
}

fn show_event(window: &MainWindow, event: Event) {
    match event {
        Event::Progress(p) => {
            let fraction = p.fraction.map_or(-1.0, |f| f as f32);
            show_status(window, StatusKind::Working, "Baixando…", &progress_detail(&p), fraction);
        }
        Event::Stage(text) => {
            window.set_status_title(text.into());
            window.set_status_fraction(-1.0);
        }
        Event::Finished(outcome) => {
            STATE.with_borrow_mut(|state| state.running = None);
            show_outcome(window, outcome);
        }
    }
}

fn show_outcome(window: &MainWindow, outcome: Outcome) {
    match outcome {
        Outcome::Saved(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let folder = short_path(path.parent().unwrap_or(&path));
            show_status(window, StatusKind::Success, "Concluído ✓", &format!("{name}\nSalvo em {folder}"), 1.0);
            STATE.with_borrow_mut(|state| state.saved = Some(path));
        }
        Outcome::Cancelled => {
            show_status(window, StatusKind::Cancelled, "Cancelado", "O download foi interrompido.", 0.0);
        }
        Outcome::Failed(error) => {
            show_status(window, StatusKind::Error, "Não foi possível baixar", &error, 0.0);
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
fn connect_window(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_content_height_changed(move |height| {
        let window = weak.unwrap();
        let width = window.window().size().to_logical(window.window().scale_factor()).width;
        window.window().set_size(LogicalSize::new(width.max(600.0), height));
    });

    let weak = window.as_weak();
    window.on_choose_folder(move || {
        let start = STATE.with_borrow(|state| state.folder.clone());
        if let Some(folder) = rfd::FileDialog::new().set_directory(start).pick_folder() {
            weak.unwrap().set_folder(short_path(&folder).into());
            STATE.with_borrow_mut(|state| state.folder = folder);
        }
    });

    let weak = window.as_weak();
    window.on_back(move || weak.unwrap().set_status_visible(false));

    let weak = window.as_weak();
    window.on_download_another(move || {
        let window = weak.unwrap();
        window.set_status_visible(false);
        // Só limpa se ainda for o link que acabou de ser baixado: um link novo fica
        if window.get_url().trim() == STATE.with_borrow(|state| state.result_url.clone()) {
            window.set_url("".into());
            window.invoke_url_edited();
        }
    });

    window.on_open_result(|| {
        if let Some(path) = STATE.with_borrow(|state| state.saved.clone()) {
            reveal_file(&path);
        }
    });

    window.window().on_close_requested(|| {
        if STATE.with_borrow(|state| state.running.is_none()) {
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
        // (o download pode ter terminado enquanto a pergunta estava na tela)
        if let Some((canceller, handle)) = STATE.with_borrow_mut(|state| state.running.take()) {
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
