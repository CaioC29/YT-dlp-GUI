//! YT-dlp GUI: liga a tela (ui/window.slint) ao resto do app.
//!
//! Para testes, aceita: YT-dlp-GUI.exe [link] [pasta]

// Sem a janela preta de console no .exe final
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod folders;
mod link;
mod net;
mod preview;
mod process;
mod settings;
#[cfg(windows)]
mod taskbar;
mod text;
mod tools;
mod updates;
mod window;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use slint::{CloseRequestResponse, ModelRc, SharedString, Timer, TimerMode};

use downloader::{Event, Format, Mode, Outcome, Request, may_exceed_1080p};
use preview::{LinkKind, Preview};
use process::Canceller;
use settings::Settings;
use tools::Tools;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION"); // a versão que está no Cargo.toml

slint::include_modules!(); // traz a MainWindow, criada a partir do window.slint

/// O que o app precisa lembrar e que não aparece na tela.
#[derive(Default)]
struct State {
    tools: Option<Tools>, // None = ainda se preparando
    settings: Settings,
    folder: PathBuf, // onde salvar os downloads
    running: Option<(Canceller, JoinHandle<()>)>,
    saved: Vec<PathBuf>,                    // o que o último download salvou
    downloaded_url: String,                 // link do último download
    preview: Canceller,                     // a prévia que está carregando
    thumbnail: Option<image::DynamicImage>, // a miniatura da prévia, no tamanho original
    link_kind: Option<LinkKind>,            // None = a prévia ainda não carregou
    last_clipboard: String,                 // último link colado sozinho
}

/// O resultado de algo que pode falhar. O erro pode ser de qualquer tipo, até um texto: o `?`
/// converte sozinho.
type Result<T, E = Box<dyn std::error::Error + Send + Sync>> = std::result::Result<T, E>;

// O estado só existe na thread da tela. As outras threads nunca mexem nele: elas pedem para a
// tela rodar um trecho de código (in_background e upgrade_in_event_loop).
// Cuidado: dentro de um STATE.with_borrow, não chame nada que também use o STATE
thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn main() -> Result<(), slint::PlatformError> {
    #[cfg(target_os = "linux")]
    check_keyboard_library();

    // O winit é a parte do Slint que cuida da janela em cada sistema
    slint::BackendSelector::new().backend_name("winit".into()).select()?;
    let window = MainWindow::new()?;
    window.set_version(APP_VERSION.into());

    let settings = Settings::load();
    let mut args = std::env::args().skip(1);
    if let Some(url) = args.next() {
        window.set_url(url.into());
    }
    // A pasta recebida ao abrir vale só desta vez: não entra nas configurações
    let folder = args.next().map_or_else(|| settings.folder.clone(), PathBuf::from);
    window.set_folder(text::compact_folder(&folder).into());
    window.set_audio(settings.mode == Mode::Audio);
    STATE.with_borrow_mut(|state| {
        state.settings = settings;
        state.folder = folder;
    });
    show_options(&window);

    connect(&window);
    window::connect(&window);
    set_up(&window);
    in_background(
        &window,
        || updates::check_for_update(APP_VERSION),
        |window, update| {
            if let Some((version, page)) = update {
                window.set_new_version_page(page.into());
                window.set_new_version(version.into());
            }
        },
    );
    window.run()
}

/// Liga cada botão da tela à função que ele chama.
fn connect(window: &MainWindow) {
    window.on_mode_changed(with_window(window, change_mode));
    window.on_option_changed(with_window(window, save_options));
    window.on_choose_folder(with_window(window, choose_folder));
    window.on_paste(with_window(window, |window| {
        let text = window.invoke_read_clipboard();
        if text.trim().is_empty() {
            // Ex.: uma imagem copiada. O link que já estiver no campo continua lá
            window.set_url_error("Não há nenhum link copiado. Copie o endereço do vídeo e clique em Colar.".into());
        } else {
            paste(window, &text);
            check_link(window);
        }
    }));
    window.on_download(with_window(window, download));
    window.on_cancel(cancel);
    window.on_back(with_window(window, |window| window.set_status_visible(false)));
    window.on_open_result(open_result);
    window.on_download_another(with_window(window, download_another));
    #[cfg(windows)]
    window.on_progress_changed(with_window(window, taskbar::show_progress));
    window.window().on_close_requested(confirm_close);

    let (weak, timer) = (window.as_weak(), Timer::default());
    window.on_url_edited(move |typing| url_edited(&weak.unwrap(), typing, &timer));
}

/// Adapta uma função que precisa da janela para ser chamada pelos botões, que não a entregam.
fn with_window<F: Fn(&MainWindow) + 'static>(window: &MainWindow, action: F) -> impl Fn() + 'static + use<F> {
    let weak = window.as_weak();
    move || action(&weak.unwrap())
}

/// Roda `work` em outra thread, para não travar a tela, e entrega o resultado a `done`, já na
/// thread da tela.
fn in_background<T: Send + 'static>(
    window: &MainWindow,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&MainWindow, T) + Send + 'static,
) -> JoinHandle<()> {
    let weak = window.as_weak();
    thread::spawn(move || {
        let result = work();
        let _ = weak.upgrade_in_event_loop(move |window| done(&window, result));
    })
}

// ---------------------------------------------------------------------------
// Preparação (primeira execução e atualização diária)
// ---------------------------------------------------------------------------
fn set_up(window: &MainWindow) {
    const FIRST_TIME: &str = "Isso só acontece na primeira vez que o app é aberto.";
    show_status(window, StatusKind::Working, "Preparando o app…", "Verificando os componentes necessários.", None);
    let last_update_check = STATE.with_borrow(|state| state.settings.last_update_check.clone());
    let weak = window.as_weak();

    let work = move || {
        let show = |title: &str, detail: &'static str, fraction| {
            let title = title.to_string();
            let _ = weak.upgrade_in_event_loop(move |window| {
                show_status(&window, StatusKind::Working, &title, detail, fraction);
            });
        };
        let tools = tools::ensure_tools(&|title, fraction| show(title, FIRST_TIME, fraction))?;

        // O yt-dlp é atualizado uma vez por dia: o YouTube muda sempre, e versões antigas param
        let today = chrono::Local::now().date_naive().to_string();
        let mut updated = false;
        if last_update_check != today {
            show("Verificando atualizações do yt-dlp…", "Isso acontece uma vez por dia.", None);
            updated = tools::update_ytdlp(&tools.ytdlp);
        }
        Ok((tools, updated.then_some(today)))
    };

    in_background(window, work, |window, result: Result<_>| match result {
        Ok((tools, updated)) => {
            STATE.with_borrow_mut(|state| {
                state.tools = Some(tools);
                if let Some(today) = updated {
                    state.settings.last_update_check = today;
                    state.settings.save();
                }
            });
            window.set_ready(true);
            window.set_status_visible(false);
            if window.get_url().trim().is_empty() {
                paste_copied_link(window);
            } else {
                window.invoke_url_edited(false); // já há um link: busca a prévia
            }
        }
        Err(error) => {
            let detail = format!("Verifique sua conexão com a internet e tente de novo.\n({error})");
            show_status(window, StatusKind::Error, "Não foi possível preparar o app", &detail, None);
        }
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
/// Preenche os menus com as opções de vídeo ou de áudio, já nas escolhas salvas.
fn show_options(window: &MainWindow) {
    fn model<'a>(names: impl Iterator<Item = &'a str>) -> ModelRc<SharedString> {
        ModelRc::from(names.map(SharedString::from).collect::<Vec<_>>().as_slice())
    }
    STATE.with_borrow_mut(|state| {
        let mode = state.settings.mode;
        let (formats, qualities) = (mode.formats(), mode.qualities());
        window.set_formats(model(formats.iter().map(|format| format.name())));
        window.set_qualities(model(qualities.iter().map(|(name, _)| *name)));

        // Se a opção salva não existir mais, fica a primeira
        let (format, quality) = state.settings.choices();
        window.set_format(formats.iter().position(|option| option.name() == format).unwrap_or(0) as i32);
        window.set_quality(qualities.iter().position(|(name, _)| name == quality).unwrap_or(0) as i32);
    });
    warn_about_quicktime(window);
}

fn change_mode(window: &MainWindow) {
    STATE.with_borrow_mut(|state| {
        state.settings.mode = if window.get_audio() { Mode::Audio } else { Mode::Video };
        state.settings.save();
    });
    show_options(window);
    offer_download(window);
}

fn save_options(window: &MainWindow) {
    STATE.with_borrow_mut(|state| {
        let mode = state.settings.mode;
        let (format, quality) = state.settings.choices();
        *format = mode.formats()[window.get_format() as usize].name().into();
        *quality = mode.qualities()[window.get_quality() as usize].0.into();
        state.settings.save();
    });
    warn_about_quicktime(window);
    offer_download(window);
}

/// Mudou o que vai ser baixado: o botão "Baixar" volta para o lugar do resultado anterior. Assim dá
/// para baixar o mesmo vídeo em outro formato sem colar o link de novo.
fn offer_download(window: &MainWindow) {
    if STATE.with_borrow(|state| state.tools.is_some() && state.running.is_none()) {
        window.set_status_visible(false);
    }
}

/// As opções que estão na tela: o formato e o limite de qualidade.
fn chosen_options(window: &MainWindow) -> (Format, Option<u32>) {
    let mode = STATE.with_borrow(|state| state.settings.mode);
    (mode.formats()[window.get_format() as usize], mode.qualities()[window.get_quality() as usize].1)
}

fn warn_about_quicktime(window: &MainWindow) {
    let (format, quality) = chosen_options(window);
    window.set_quicktime_warning(may_exceed_1080p(format, quality));
}

fn choose_folder(window: &MainWindow) {
    let start = STATE.with_borrow(|state| state.folder.clone());
    if let Some(folder) = rfd::FileDialog::new().set_directory(start).pick_folder() {
        window.set_folder(text::compact_folder(&folder).into());
        STATE.with_borrow_mut(|state| {
            state.settings.folder = folder.clone();
            state.folder = folder;
            state.settings.save();
        });
        offer_download(window);
    }
}

// ---------------------------------------------------------------------------
// Link e prévia
// ---------------------------------------------------------------------------
fn paste(window: &MainWindow, text: &str) {
    window.set_url(text.trim().into());
    window.invoke_url_edited(false);
}

/// Confere o link e, se ele estiver errado, explica na tela.
fn check_link(window: &MainWindow) -> bool {
    let url = window.get_url();
    let error = if link::looks_valid(&url) {
        ""
    } else if url.trim().is_empty() {
        "Cole aqui o link de um vídeo ou de uma playlist."
    } else {
        "Isso não parece ser um link. Copie o endereço completo do vídeo, que começa com https://"
    };
    window.set_url_error(error.into());
    error.is_empty()
}

/// Se há um link copiado (e ainda não colado), cola sozinho.
fn paste_copied_link(window: &MainWindow) {
    let busy = STATE.with_borrow(|state| state.tools.is_none() || state.running.is_some());
    if busy || !window.get_url().trim().is_empty() {
        return;
    }
    let text = window.invoke_read_clipboard().trim().to_string();
    let is_new = STATE.with_borrow(|state| state.last_clipboard != text);
    if is_new && link::looks_valid(&text) {
        paste(window, &text);
        STATE.with_borrow_mut(|state| state.last_clipboard = text);
    }
}

fn url_edited(window: &MainWindow, typing: bool, timer: &Timer) {
    let url = window.get_url().trim().to_string();
    timer.stop();
    window.set_url_error("".into());
    window.set_preview_visible(false);

    let canceller = Canceller::default();
    let (tools, is_new) = STATE.with_borrow_mut(|state| {
        std::mem::replace(&mut state.preview, canceller.clone()).cancel(); // a prévia do link antigo
        state.link_kind = None;
        (state.tools.clone(), state.running.is_none() && url != state.downloaded_url)
    });
    let Some(tools) = tools else { return }; // o app ainda está se preparando
    if is_new {
        window.set_status_visible(false); // colou outro link: o botão "Baixar" volta
    }
    if link::looks_valid(&url) {
        // Digitando, espera a pessoa parar antes de buscar a prévia
        let delay = Duration::from_millis(if typing { 600 } else { 0 });
        let weak = window.as_weak();
        timer.start(TimerMode::SingleShot, delay, move || {
            load_preview(&weak.unwrap(), tools.clone(), url.clone(), canceller.clone());
        });
    }
}

fn load_preview(window: &MainWindow, tools: Tools, url: String, canceller: Canceller) {
    show_preview(window, Preview { title: "Carregando a prévia…".into(), ..Default::default() });
    let thread_canceller = canceller.clone();
    let work = move || preview::fetch(&tools, &url, &thread_canceller);
    in_background(window, work, move |window, result| {
        if canceller.is_cancelled() {
            return; // o link já mudou
        }
        match result {
            Ok(preview) => {
                STATE.with_borrow_mut(|state| state.link_kind = Some(preview.kind));
                show_preview(window, preview);
            }
            Err(error) => {
                let (title, subtitle) = ("Não foi possível ler este link".into(), error.to_string());
                show_preview(window, Preview { title, subtitle, ..Default::default() });
                window.set_preview_failed(true);
            }
        }
    });
}

fn show_preview(window: &MainWindow, preview: Preview) {
    STATE.with_borrow_mut(|state| state.thumbnail = preview.image);
    draw_thumbnail(window);
    window.set_preview_title(text::shorten(&preview.title, 90).into());
    window.set_preview_subtitle(preview.subtitle.into());
    window.set_preview_tag(preview.tag.into());
    window.set_offers_playlist(preview.kind == LinkKind::VideoInPlaylist);
    window.set_whole_playlist(false);
    window.set_preview_failed(false);
    window.set_preview_visible(true);
}

/// Refaz a miniatura se o zoom mudou, para ela continuar nítida.
fn redraw_thumbnail(window: &MainWindow) {
    let drawn = window.get_preview_image().size().width;
    if drawn != 0 && drawn != preview::thumbnail_size(thumbnail_scale(window))[0] {
        draw_thumbnail(window);
    }
}

fn thumbnail_scale(window: &MainWindow) -> f32 {
    window.get_zoom() * window.window().scale_factor()
}

fn draw_thumbnail(window: &MainWindow) {
    let scale = thumbnail_scale(window);
    let image = STATE.with_borrow(|state| state.thumbnail.as_ref().map(|image| preview::thumbnail(image, scale)));
    window.set_preview_image(image.unwrap_or_default());
}

// ---------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------
/// O botão "Baixar" (e o "Tentar de novo").
fn download(window: &MainWindow) {
    let (tools, is_running) = STATE.with_borrow(|state| (state.tools.clone(), state.running.is_some()));
    if is_running {
        return;
    }
    let Some(tools) = tools else {
        // A preparação falhou e a pessoa clicou em "Tentar de novo"
        if window.get_status_kind() == StatusKind::Error {
            set_up(window);
        }
        return;
    };
    let url = window.get_url().trim().to_string();
    if !check_link(window) {
        window.invoke_focus_link();
        return;
    }

    let (format, quality) = chosen_options(window);
    let request = STATE.with_borrow_mut(|state| {
        state.saved.clear();
        state.downloaded_url = url.clone();
        let playlist = match state.link_kind {
            Some(LinkKind::Video) => false,
            Some(LinkKind::VideoInPlaylist) => window.get_whole_playlist(),
            Some(LinkKind::Playlist) => true,
            None => link::is_playlist_only(&url), // clicou antes de a prévia carregar
        };
        Request { url, format, quality, folder: state.folder.clone(), playlist }
    });
    show_status(
        window,
        StatusKind::Working,
        "Iniciando…",
        "Lendo as informações do link. Isso leva alguns segundos.",
        None,
    );

    let canceller = Canceller::default();
    let (weak, thread_canceller) = (window.as_weak(), canceller.clone());
    let work = move || {
        downloader::download(&tools, &request, &thread_canceller, |event| {
            let _ = weak.upgrade_in_event_loop(move |window| show_event(&window, event));
        })
    };
    let handle = in_background(window, work, |window, outcome| {
        STATE.with_borrow_mut(|state| state.running = None);
        if !matches!(outcome, Outcome::Cancelled) {
            window::call_attention(window);
        }
        show_outcome(window, outcome);
    });
    STATE.with_borrow_mut(|state| state.running = Some((canceller, handle)));
}

fn cancel() {
    STATE.with_borrow(|state| {
        if let Some((canceller, _)) = &state.running {
            canceller.cancel();
        }
    });
}

fn show_event(window: &MainWindow, event: Event) {
    match event {
        Event::Progress(p) => {
            let title = match (p.index, p.count) {
                (Some(index), Some(count)) if count > 1 => format!("Baixando {index} de {count}…"),
                _ => "Baixando…".into(),
            };
            show_status(window, StatusKind::Working, &title, &text::progress(&p), p.fraction);
        }
        Event::Stage(title) => {
            window.set_status_title(title.into());
            window.set_status_fraction(-1.0); // etapas sem porcentagem
        }
    }
}

fn show_outcome(window: &MainWindow, outcome: Outcome) {
    match outcome {
        Outcome::Saved { files, failures } => {
            let saved = match &files[..] {
                [file] => format!("{}\nSalvo em ", file.file_name().unwrap_or_default().display()),
                _ => format!("{} arquivos salvos em ", files.len()),
            };
            let folder = STATE.with_borrow_mut(|state| {
                state.saved = files;
                result_folder(&state.saved).unwrap_or(&state.folder).to_path_buf()
            });
            let detail = saved + &text::folder(&folder) + &text::failures(&failures);
            show_status(window, StatusKind::Success, "Concluído", &detail, Some(1.0));
        }
        Outcome::Cancelled => {
            show_status(window, StatusKind::Cancelled, "Cancelado", "O download foi interrompido.", None);
        }
        Outcome::Failed(error) => {
            show_status(window, StatusKind::Error, "Não foi possível baixar", &error, None);
        }
    }
}

/// Mostra o painel do download. A fração vai de 0 a 1 (None = não dá para saber).
fn show_status(window: &MainWindow, kind: StatusKind, title: &str, detail: &str, fraction: Option<f64>) {
    window.set_status_kind(kind);
    window.set_status_title(title.into());
    window.set_status_detail(detail.into());
    window.set_status_fraction(fraction.unwrap_or(-1.0) as f32);
    window.set_status_visible(true);
}

fn download_another(window: &MainWindow) {
    window.set_status_visible(false);
    // Só limpa se ainda for o link que acabou de ser baixado: um link novo fica
    if STATE.with_borrow(|state| window.get_url().trim() == state.downloaded_url) {
        paste(window, "");
    }
    window.invoke_focus_link();
}

/// Fechar a janela no meio de um download pede confirmação e cancela.
fn confirm_close() -> CloseRequestResponse {
    if STATE.with_borrow(|state| state.running.is_none()) {
        return CloseRequestResponse::HideWindow;
    }
    let answer = rfd::MessageDialog::new()
        .set_title("Download em andamento")
        .set_description("Um download está em andamento. Cancelar e sair?")
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    if answer != rfd::MessageDialogResult::Yes {
        return CloseRequestResponse::KeepWindowShown;
    }
    // (o download pode ter terminado enquanto a pergunta estava na tela)
    if let Some((canceller, handle)) = STATE.with_borrow_mut(|state| state.running.take()) {
        canceller.cancel();
        let _ = handle.join(); // dá tempo de apagar os arquivos incompletos
    }
    CloseRequestResponse::HideWindow
}

// ---------------------------------------------------------------------------
// Abrir a pasta
// ---------------------------------------------------------------------------
/// A pasta onde ficaram todos os arquivos (numa playlist, a subpasta com o nome dela).
fn result_folder(files: &[PathBuf]) -> Option<&Path> {
    let folder = files.first()?.parent()?;
    files.iter().all(|file| file.parent() == Some(folder)).then_some(folder)
}

fn open_result() {
    STATE.with_borrow(|state| match &state.saved[..] {
        [file] if file.exists() => reveal_file(file),
        saved => open_folder(result_folder(saved).filter(|folder| folder.exists()).unwrap_or(&state.folder)),
    });
}

/// Abre a pasta no Explorer / Finder / gerenciador de arquivos.
fn open_folder(folder: &Path) {
    let program = match std::env::consts::OS {
        "windows" => "explorer",
        "macos" => "open",
        _ => "xdg-open",
    };
    let _ = Command::new(program).arg(folder).spawn();
}

/// Abre a pasta já com o arquivo selecionado (quando o sistema permite).
fn reveal_file(file: &Path) {
    let _ = match std::env::consts::OS {
        "windows" => Command::new("explorer").arg("/select,").arg(file).spawn(),
        "macos" => Command::new("open").arg("-R").arg(file).spawn(),
        _ => return open_folder(file.parent().unwrap_or(file)),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_folder_of_the_result() {
        let folder = Path::new("pasta");
        assert_eq!(result_folder(&[folder.join("a"), folder.join("b")]), Some(folder));
        assert_eq!(result_folder(&[folder.join("a"), folder.join("lista").join("b")]), None);
        assert_eq!(result_folder(&[]), None);
    }
}
