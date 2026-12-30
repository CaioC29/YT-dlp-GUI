//! YT-dlp GUI: liga a tela (ui/window.slint) ao yt-dlp (downloader.rs).
//!
//! Para testes, aceita: YT-dlp-GUI.exe [link] [pasta]

// Sem a janela preta de console no .exe final
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod settings;
mod tools;
mod updates;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use slint::{Image, LogicalSize, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode};

use downloader::{
    AUDIO_FORMATS, AUDIO_QUALITIES, Canceller, Event, Outcome, Progress, Request, VIDEO_FORMATS, VIDEO_QUALITIES,
    format_time, is_playlist_only, is_unavailable, looks_like_url, may_exceed_1080p, shorten,
};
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
    saved: Vec<PathBuf>, // o que o último download salvou
    result_url: String, // link do último download
    preview_number: u64, // descarta respostas de prévias antigas
    preview_is_playlist: Option<bool>, // None = a prévia ainda não carregou
    last_clipboard: String, // último link colado sozinho
}

// O estado só existe na thread da tela. As outras threads nunca mexem nele: elas pedem para a
// tela rodar um trecho de código (upgrade_in_event_loop), e esse trecho usa o STATE.
//
// Uso: STATE.with_borrow(|state| ...) para ler e STATE.with_borrow_mut(|state| ...) para mudar.
// Dentro dos parênteses, não abra janelas nem chame funções que também usem o STATE: o Rust
// fecha o app se o mesmo dado for emprestado duas vezes.
thread_local!(static STATE: RefCell<State> = RefCell::default());

fn main() -> Result<(), slint::PlatformError> {
    #[cfg(target_os = "linux")]
    check_keyboard_library();

    // O winit é a parte do Slint que cuida da janela em cada sistema
    slint::BackendSelector::new().backend_name("winit".into()).select()?;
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

    #[cfg(windows)]
    use_exe_icon(&window);
    connect_options(&window);
    connect_preview(&window);
    connect_download(&window);
    connect_window(&window);
    start_setup(&window);
    look_for_new_version(&window);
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
                if window.get_url().trim().is_empty() {
                    paste_copied_link(&window);
                } else {
                    window.invoke_url_edited(false); // já há um link: busca a prévia
                }
            }
            Err(error) => {
                let detail = format!("Verifique sua conexão com a internet e tente de novo.\n({error})");
                show_status(&window, StatusKind::Error, "Não foi possível preparar o app", &detail, 0.0);
            }
        });
    });
}

/// Mostra a faixa "Saiu a versão..." se houver uma versão mais nova.
fn look_for_new_version(window: &MainWindow) {
    let weak = window.as_weak();
    thread::spawn(move || {
        if let Some((version, page)) = updates::check_for_update(APP_VERSION) {
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_new_version_page(page.into());
                window.set_new_version(version.into());
            });
        }
    });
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

/// Em sessões X11, o Linux precisa desta biblioteca para o teclado. Ela costuma vir com o
/// sistema, mas, sem ela, o app fecharia sem explicar nada.
#[cfg(target_os = "linux")]
fn check_keyboard_library() {
    use std::ffi::{c_char, c_int, c_void};
    // `unsafe`: função do próprio Linux, que o Rust não tem como conferir. Ela tenta abrir a
    // biblioteca e devolve nulo se não achar
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    }
    let is_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let uses_wayland = is_set("WAYLAND_DISPLAY") || is_set("WAYLAND_SOCKET");
    if uses_wayland || !unsafe { dlopen(c"libxkbcommon-x11.so.0".as_ptr(), 1) }.is_null() {
        return;
    }
    let text = "Falta a biblioteca libxkbcommon-x11. Instale-a pelo gerenciador de pacotes do seu Linux \
                (no Ubuntu e no Debian: sudo apt install libxkbcommon-x11-0) e abra o app de novo.";
    eprintln!("{text}");
    rfd::MessageDialog::new().set_title("YT-dlp GUI").set_description(text).show();
    std::process::exit(1);
}

// ---------------------------------------------------------------------------
// Opções
// ---------------------------------------------------------------------------
fn show_settings(window: &MainWindow, settings: &Settings) {
    let model = |options: &[&str]| {
        let items: Vec<SharedString> = options.iter().map(|option| (*option).into()).collect();
        ModelRc::from(items.as_slice())
    };
    // A posição da opção salva no menu (se ela não existir mais, fica a primeira)
    let position = |options: &[&str], saved: &str| options.iter().position(|option| *option == saved).unwrap_or(0) as i32;
    window.set_video_formats(model(&VIDEO_FORMATS));
    window.set_video_qualities(model(&VIDEO_QUALITIES));
    window.set_audio_formats(model(&AUDIO_FORMATS));
    window.set_audio_qualities(model(&AUDIO_QUALITIES));
    window.set_audio(settings.mode == "Áudio");
    window.set_video_format(position(&VIDEO_FORMATS, &settings.video_format));
    window.set_video_quality(position(&VIDEO_QUALITIES, &settings.video_quality));
    window.set_audio_format(position(&AUDIO_FORMATS, &settings.audio_format));
    window.set_audio_quality(position(&AUDIO_QUALITIES, &settings.audio_quality));
}

fn connect_options(window: &MainWindow) {
    window.on_may_exceed_1080p(|format, quality| {
        may_exceed_1080p(VIDEO_FORMATS[format as usize], VIDEO_QUALITIES[quality as usize])
    });

    let weak = window.as_weak();
    window.on_choices_changed(move || {
        let window = weak.unwrap();
        STATE.with_borrow_mut(|state| {
            let settings = &mut state.settings;
            settings.mode = if window.get_audio() { "Áudio" } else { "Vídeo" }.into();
            settings.video_format = VIDEO_FORMATS[window.get_video_format() as usize].into();
            settings.video_quality = VIDEO_QUALITIES[window.get_video_quality() as usize].into();
            settings.audio_format = AUDIO_FORMATS[window.get_audio_format() as usize].into();
            settings.audio_quality = AUDIO_QUALITIES[window.get_audio_quality() as usize].into();
            settings::save(settings);
        });
    });

    let weak = window.as_weak();
    window.on_choose_folder(move || {
        let start = STATE.with_borrow(|state| state.folder.clone());
        if let Some(folder) = rfd::FileDialog::new().set_directory(start).pick_folder() {
            weak.unwrap().set_folder(short_path(&folder).into());
            STATE.with_borrow_mut(|state| {
                state.settings.folder = folder.clone();
                state.folder = folder;
                settings::save(&state.settings);
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Link e prévia
// ---------------------------------------------------------------------------
fn paste(window: &MainWindow, text: &str) {
    window.set_url(text.trim().into());
    window.invoke_url_edited(false);
}

/// Se há um link copiado (e ainda não colado), cola sozinho.
fn paste_copied_link(window: &MainWindow) {
    let busy = STATE.with_borrow(|state| state.tools.is_none() || state.running.is_some());
    if busy || !window.get_url().trim().is_empty() {
        return;
    }
    let text = window.invoke_read_clipboard().trim().to_string();
    let is_new = STATE.with_borrow(|state| state.last_clipboard != text);
    if is_new && looks_like_url(&text) {
        paste(window, &text);
        STATE.with_borrow_mut(|state| state.last_clipboard = text);
    }
}

fn connect_preview(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_paste(move || {
        let window = weak.unwrap();
        let text = window.invoke_read_clipboard();
        paste(&window, &text);
    });

    // Voltou para a janela: talvez tenha copiado um link no navegador
    let weak = window.as_weak();
    window.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::Focused(true) = event {
            let weak = weak.clone();
            Timer::single_shot(Duration::from_millis(50), move || paste_copied_link(&weak.unwrap()));
        }
        EventResult::Propagate
    });

    let timer = Timer::default();
    let weak = window.as_weak();
    window.on_url_edited(move |typing| {
        let window = weak.unwrap();
        let url = window.get_url().trim().to_string();
        timer.stop();
        window.set_preview_visible(false);

        let (tools, number, new_link) = STATE.with_borrow_mut(|state| {
            state.preview_number += 1;
            state.preview_is_playlist = None;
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
        // Digitando, espera a pessoa parar antes de buscar a prévia
        let delay = Duration::from_millis(if typing { 600 } else { 0 });
        timer.start(TimerMode::SingleShot, delay, move || {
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
                Ok(p) => {
                    show_preview(&window, image, &shorten(&p.title, 90), &p.subtitle, &p.tag);
                    window.set_offers_playlist(p.offers_playlist);
                    STATE.with_borrow_mut(|state| state.preview_is_playlist = Some(p.is_playlist));
                }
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
    window.set_offers_playlist(false);
    window.set_whole_playlist(false);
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
        (AUDIO_FORMATS[window.get_audio_format() as usize], AUDIO_QUALITIES[window.get_audio_quality() as usize])
    } else {
        (VIDEO_FORMATS[window.get_video_format() as usize], VIDEO_QUALITIES[window.get_video_quality() as usize])
    };
    let (folder, preview_is_playlist) = STATE.with_borrow_mut(|state| {
        state.saved.clear();
        (state.folder.clone(), state.preview_is_playlist)
    });
    let playlist = match preview_is_playlist {
        Some(is_playlist) => is_playlist || (window.get_offers_playlist() && window.get_whole_playlist()),
        None => is_playlist_only(&url), // clicou antes de a prévia carregar
    };
    let request = Request { url, audio, format: format.into(), quality: quality.into(), folder, playlist };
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
            let title = match (p.index, p.count) {
                (Some(index), Some(count)) if count > 1 => format!("Baixando {index} de {count}…"),
                _ => "Baixando…".into(),
            };
            show_status(window, StatusKind::Working, &title, &progress_detail(&p), fraction);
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
        Outcome::Saved { files, failures } => {
            let folder = STATE.with_borrow_mut(|state| {
                state.saved = files.clone();
                result_folder(&files).unwrap_or(state.folder.clone())
            });
            let mut detail = match &files[..] {
                [file] => format!("{}\nSalvo em ", file.file_name().unwrap_or_default().to_string_lossy()),
                _ => format!("{} arquivos salvos em ", files.len()),
            };
            detail += &short_path(&folder);
            detail += &failures_text(&failures);
            show_status(window, StatusKind::Success, "Concluído ✓", &detail, 1.0);
        }
        Outcome::Cancelled => {
            show_status(window, StatusKind::Cancelled, "Cancelado", "O download foi interrompido.", 0.0);
        }
        Outcome::Failed(error) => {
            show_status(window, StatusKind::Error, "Não foi possível baixar", &error, 0.0);
        }
    }
}

/// Explica os vídeos da playlist que não vieram (vazio se vieram todos).
fn failures_text(failures: &[String]) -> String {
    let all_unavailable = failures.iter().all(|reason| is_unavailable(reason));
    match (failures, all_unavailable) {
        ([], _) => String::new(),
        ([_], true) => "\n1 vídeo está indisponível no YouTube (removido, privado ou bloqueado) e foi pulado.".into(),
        (_, true) => format!(
            "\n{} vídeos estão indisponíveis no YouTube (removidos, privados ou bloqueados) e foram pulados.",
            failures.len()
        ),
        ([reason], _) => format!("\n1 vídeo não pôde ser baixado: {reason}"),
        ([.., last], _) => format!("\n{} vídeos não puderam ser baixados. Exemplo: {last}", failures.len()),
    }
}

/// A pasta onde ficaram todos os arquivos (numa playlist, a subpasta com o nome dela).
fn result_folder(files: &[PathBuf]) -> Option<PathBuf> {
    let folder = files.first()?.parent()?;
    files.iter().all(|file| file.parent() == Some(folder)).then(|| folder.to_path_buf())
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
    parts.extend(p.speed.map(human_speed));
    if p.fraction.is_some_and(|fraction| fraction < 1.0) {
        parts.extend(p.eta.map(|eta| format!("{} restantes", format_time(eta))));
    }
    parts.retain(|part| !part.is_empty());
    parts.join("  ·  ")
}

fn human_speed(bytes_per_second: f64) -> String {
    const KB: f64 = 1024.0;
    match bytes_per_second {
        speed if speed < KB => format!("{speed:.0} B/s"),
        speed if speed < KB * KB => format!("{:.0} KB/s", speed / KB),
        speed => format!("{:.1} MB/s", speed / KB / KB),
    }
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
    window.on_back(move || weak.unwrap().set_status_visible(false));

    let weak = window.as_weak();
    window.on_download_another(move || {
        let window = weak.unwrap();
        window.set_status_visible(false);
        // Só limpa se ainda for o link que acabou de ser baixado: um link novo fica
        if window.get_url().trim() == STATE.with_borrow(|state| state.result_url.clone()) {
            window.set_url("".into());
            window.invoke_url_edited(false);
        }
        window.invoke_focus_link();
    });

    window.on_open_result(|| {
        let (saved, folder) = STATE.with_borrow(|state| (state.saved.clone(), state.folder.clone()));
        match &saved[..] {
            [file] if file.exists() => reveal_file(file),
            _ => open_folder(&result_folder(&saved).filter(|folder| folder.exists()).unwrap_or(folder)),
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

/// Abre a pasta no Explorer / Finder / gerenciador de arquivos.
fn open_folder(folder: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = Command::new(program).arg(folder).spawn();
}

/// Abre a pasta já com o arquivo selecionado (quando o sistema permite).
fn reveal_file(file: &Path) {
    let _ = if cfg!(windows) {
        Command::new("explorer").arg("/select,").arg(file).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(file).spawn()
    } else {
        return open_folder(file.parent().unwrap_or(file));
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_failures() {
        let gone = "Este vídeo não está disponível.".to_string();
        let other = "Este vídeo tem restrição de idade e exige login.".to_string();
        assert_eq!(failures_text(&[]), "");
        assert!(failures_text(&[gone.clone()]).starts_with("\n1 vídeo está indisponível"));
        assert!(failures_text(&[gone.clone(), gone.clone()]).starts_with("\n2 vídeos estão indisponíveis"));
        assert!(failures_text(&[gone, other.clone()]).ends_with(&format!("Exemplo: {other}")));
    }

    #[test]
    fn finds_the_folder_of_the_result() {
        let folder = Path::new("pasta");
        assert_eq!(result_folder(&[folder.join("a"), folder.join("b")]), Some(folder.to_path_buf()));
        assert_eq!(result_folder(&[folder.join("a"), folder.join("lista").join("b")]), None);
        assert_eq!(result_folder(&[]), None);
    }
}
