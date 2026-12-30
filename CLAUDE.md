# YT-dlp GUI

App com interface gráfica para baixar vídeos e áudios com o yt-dlp. É a v2 do
[Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp) (um `.bat` com menu), que tem
um tutorial no YouTube apontando para ele. Converse com o usuário em português.

Feito em Rust, com a tela em Slint. Até a 2.0.0 era em Python (CustomTkinter + PyInstaller): esse
código está na tag `v2.0.0`.

## Onde paramos (30/12/2026)

A migração para Rust está na branch `prototipo-rust` e vai sair como **3.0.0**. O plano e os
motivos estão em `docs/migracao-rust.md`. Etapas 1 a 6 concluídas; falta a 7:

1. ~~Lançar a `v3.0.0-beta.1`~~ (publicada em 30/12/2026, como pre-release).
2. **Esperando:** o usuário testa no Windows e no Mac, e amigos dele no Linux. Se algo falhar,
   corrigir e lançar uma `beta.2`. Ninguém ainda viu a tela nem
   baixou vídeos com a versão em Rust no Mac e no Linux.
3. Com os testes aprovados e o ok do usuário, juntar na `main` e lançar a `3.0.0`. O README da `main` continua o da 2.0.0 até lá.

## Prioridades do usuário (guiam todas as decisões)

1. Simples para quem usa: um arquivo, dois cliques, sem instalar nada.
2. Leve.
3. Fácil de manter e atualizar: o usuário vem de script `.bat`, então o código deve
   ser legível, com comentários em português.
4. Funcionar em Windows, macOS e Linux.

## Cuidados ao trabalhar aqui

- **Poupe os SSDs do usuário** (pedido dele em 30/12/2026): deixe para o GitHub Actions o que
  grava muito, como o teste `installs_everything` (~250 MB de download). Aqui, use a compilação
  de desenvolvimento e gere a versão final só quando ela for necessária. Apague os dados de teste.
- Rodar: `cargo run`. Testar: `cargo test`. Versão final: `cargo build --release` (~1 a 2 min).
  O `rust-toolchain.toml` já escolhe o compilador certo (MSVC no Windows).
- `YTDLP_GUI_DIR` troca a pasta de dados do app: use nos testes, para não mexer na do usuário.
- Para testar pela janela no Windows, sem mexer no mouse: abra o app com `[link] [pasta]`, clique
  pelo nome dos botões com UI Automation (PowerShell) e tire prints com `PrintWindow`. Os menus de
  formato e qualidade não aceitam esse clique: mande teclas com `PostMessage` (Tab e setas).
- Vídeos de teste: `jNQXAC9IVRw` (19 s) e `aqz-KE-bpKQ` (10 min, para cancelar). Playlists:
  `PL6IaIsEjSbf96XFRuNccS_RuEXwNdsoEu` (4 vídeos) e `PLRfY4Rc-GWzhdCvSPR7aTV0PJjjiSAGMs` (8, com 2
  indisponíveis).
- O colar sozinho é testado no GitHub Actions (`.github/testar_colar.ps1`), porque o teste troca o
  que está na área de transferência.
- O `gh` não está instalado. Sem login, a API do GitHub não mostra os logs do Actions, só os
  avisos (`check-runs/<id>/annotations`), e aceita 60 consultas por hora. Por isso o `release.yml`
  manda os erros para os avisos.

## Decisões tomadas (e por quê)

- **Rust + Slint** (29/12/2026), no lugar do Python: abre quase na hora, usa menos memória e não se
  descompacta a cada abertura. egui e Tauri foram descartados (`docs/migracao-rust.md`). Antes, C#/WPF
  foi descartado por só rodar no Windows, e o Electron, por ser pesado.
- **Licença gratuita do Slint:** exige o selo oficial (`assets/MadeWithSlint-logo-*.png`, sem
  alterar) numa página pública, de preferência onde o app é baixado. Ele está no README, e o
  `release.yml` o põe em toda Release. Não tire.
- **Ferramentas externas baixadas pelo próprio app** na primeira execução, para a pasta
  `tools::app_data_dir()/bin` (no Windows: `%LOCALAPPDATA%\YT-dlp-GUI\bin`):
  - yt-dlp: executável oficial (`releases/latest/download/yt-dlp.exe`, `yt-dlp_macos`,
    `yt-dlp_linux[_aarch64]`). `yt-dlp -U` roda uma vez por dia.
  - ffmpeg/ffprobe: primeiro procura um ffmpeg já instalado (PATH e, no Mac/Linux,
    `/opt/homebrew/bin` etc.). Se não achar, baixa:
    - Windows: gyan.dev `ffmpeg-release-essentials.zip` (~120 MB; o build do yt-dlp tem
      206 MB).
    - macOS: ffmpeg.martin-riedl.de (`ffmpeg.zip` e `ffprobe.zip` separados, arm64/amd64).
    - Linux: yt-dlp/FFmpeg-Builds `.tar.xz`.
  - **Deno** (`.zip` de ~44 MB, 101 MB descompactado, github.com/denoland/deno): o
    YouTube exige um interpretador de JavaScript (EJS) para resolver o "desafio" do
    player. Ele é passado com `--js-runtimes deno:<caminho>`. É o recomendado pelo
    yt-dlp, que o roda sem permissões (sem acesso a arquivos nem à rede). Antes usávamos
    o QuickJS-NG (~2 MB), mas ele levava ~7,3 s por vídeo para resolver o desafio, sem
    cache, contra ~0,7 s do Deno. O usuário decidiu trocar em 14/12/2026.
- **Windows:** `.cargo/config.toml` embute o Visual C++ no `.exe` (sem isso, ele pediria o
  `VCRUNTIME140.dll`); `.github/conferir_dlls.ps1` confere. A janela usa o ícone de dentro do `.exe`
  (`use_exe_icon`, no `main.rs`), porque o do Slint ficava serrilhado na barra de título.
- **Linux:** em sessões X11, o Slint precisa da `libxkbcommon-x11`; sem ela, o app avisa e fecha
  (`check_keyboard_library`). O `rfd` fica sem as opções padrão, que exigiriam a biblioteca do Wayland.
- **IPv4 primeiro** também nos downloads das ferramentas (`tools::http_get`): na conexão do usuário,
  o site do ffmpeg levou 9 minutos pelo IPv6 e segundos pelo IPv4.

## Estrutura

- `ui/window.slint`: a tela, com as cores no topo.
- `src/main.rs`: liga a tela ao resto. O trabalho demorado roda em threads, que pedem para a tela
  rodar um trecho de código (`upgrade_in_event_loop`). O estado fica no `STATE`, que só existe na
  thread da tela.
- `src/downloader.rs`: prévia (`yt-dlp -J --flat-playlist --no-playlist`), montagem do comando
  (`build_args`), leitura do progresso e tradução dos erros (`friendly_error`). O yt-dlp imprime
  linhas que o app lê: `@@P` para progresso, `@@S` para etapas de pós-processamento e `@@F` para o
  arquivo final. Os campos vêm em JSON (conversão `j` do modelo de saída), só com ASCII, porque o
  `yt-dlp.exe` escreve em cp1252 no Windows. O `--encoding utf-8` corrige as mensagens e o
  `--print`, mas não o `--progress-template`. Se o arquivo já existe, baixa de novo e substitui.
- `src/tools.rs`: pastas, downloads, extração e processos (sem janela de console no Windows; grupo
  de processos no Mac e no Linux, para o cancelamento encerrar tudo).
- `src/settings.rs`: `settings.json`, com os mesmos campos da 2.0.0.
- `src/updates.rs`: aviso de versão nova. A cada abertura, consulta as Releases pela API do GitHub
  e, se houver uma mais nova, mostra uma faixa com um botão que abre a página da Release (não se
  atualiza sozinho). Só quem usa beta é avisado de betas. Sem internet, não mostra nada.
- `build.rs`: compila a tela e põe o ícone no `.exe`.
- `assets/`: `icon.svg` (desenhado pelo usuário; fundo azul `#5865f2` e seta branca, aprovado em
  30/12/2026) e os ícones gerados a partir dele por `gerar_icones.py`. O script é em Python, precisa
  do Pillow e só serve quando o desenho muda; o usuário quis mantê-lo.
- `CHANGELOG.md`: novidades por versão, escritas para quem usa o app. O
  `.github/notas_da_versao.py` (roda no GitHub) extrai a seção da versão, que vira o texto da Release.
- `.github/workflows/release.yml`: a cada envio, testa e compila em windows-latest, macos-latest (só
  chip Apple) e ubuntu-22.04 (glibc mais antiga, para rodar em mais distribuições). Nas tags `v*`,
  também cria a Release (com hífen na tag, sai como pre-release). Falha, antes de compilar, se a tag
  não bater com a `version` do `Cargo.toml` ou se faltar a seção no `CHANGELOG.md`.

## O que já aprendemos

As datas até 19/12/2026 são da versão em Python. As opções do yt-dlp continuam as mesmas (os
comandos das duas versões foram comparados e saíram iguais).

- A prévia usa `--extractor-args youtube:player_skip=js`: ela só precisa de título,
  capa e duração, então pula o desafio (~2,7 s em vez de ~4 s). No download não dá
  para pular.
- O Deno não é atualizado pelo app (o yt-dlp exige Deno 2.0 ou mais novo).
- O usuário testou pela janela (14/12/2026) e funcionou tudo: dois MP4 de ~740 MB, um
  MP3 com título cheio de símbolos e um título com "/" (o yt-dlp troca por "⧸"); as
  configurações foram salvas e não sobrou nenhum `.part`.
- Playlist testada pelo usuário (14/12/2026), com um link do YouTube Music com 58
  itens: baixou os 9 disponíveis, na subpasta com o nome da playlist. Os outros 49 estão
  indisponíveis no YouTube para qualquer cliente (o próprio YouTube avisa "49 unavailable
  videos are hidden"). Por isso o app agora explica essas falhas como "indisponíveis no
  YouTube" (`downloader::is_unavailable`), e "Abrir pasta" abre a subpasta da playlist.
- Título com acento testado pelo usuário: o arquivo saiu certo, mas o nome na tela
  vinha quebrado ("V��deo"). Corrigido com os `@@` em JSON e testado sem interface com
  acento, emoji e japonês.
- Testado pelo usuário no Mac (15/12/2026, `v2.0.0-beta.1`): o app abriu e baixou um
  MP4, mas o QuickTime tocou só o áudio. Causa: acima de 1080p o YouTube costuma ter só
  VP9/AV1, sem H.264 (vídeo do teste: `8AB-Yu6yB_w`, 1440p). O usuário preferiu avisar
  na tela (`downloader::may_exceed_1080p`) a limitar o
  "Melhor disponível" ao H.264 ou converter depois de baixar.
- **Velocidade** (15/12/2026): o YouTube limita cada conexão (~14 MB/s no teste). Por
  isso o app usa `-N 4` e, no YouTube, prefere a versão m3u8 (em pedaços) para MP4 e MOV,
  com a mesma resolução e codec. Do clique ao fim, no vídeo `8AB-Yu6yB_w`: 1440p de 68 s
  para 25 s; 1080p de 33 s para 13 s. Com `-N 8` baixava ~35% mais rápido que com 4, mas
  ficamos com 4 para não arriscar bloqueio. WEBM e áudio não mudam.
- **Pasta temporária** (15/12/2026): o download e as conversões acontecem numa pasta
  oculta `.yt-dlp-gui-xxxxxxxx`, dentro da pasta escolhida, e o app leva só o
  arquivo pronto para fora (`move_to_folder`). O yt-dlp nunca trabalha direto na pasta
  escolhida: ele apagava outros arquivos do mesmo vídeo (o MP4 ao baixar o MOV, o WEBM e
  imagens ao baixar áudio; acontecia até a beta.2). Fica ali, e não na pasta do app, para estar no mesmo disco (mover é
  instantâneo, até em HD externo). Ela é apagada no fim, com sucesso, erro ou
  cancelamento; sobras de mais de 24 h (app morto no meio) são apagadas no download
  seguinte.
- **Sobras do yt-dlp** (15/12/2026): o `yt-dlp.exe` se descompacta (~30 MB, `_MEIxxxx`) na
  pasta temporária e, ao ser encerrado à força no cancelamento, não apagava. Agora
  `tools::private_temp()` dá a cada execução uma pasta em `app_data_dir()/temp`, apagada no
  fim (inclui o cache do Deno, `DENO_DIR`). Toda execução nova do yt-dlp deve usá-la.
- **Gravação em disco** (medida em 15/12/2026): ~6x o tamanho do vídeo em MP4 (5,4 GB para
  900 MB), igual na beta.2. São 2x para baixar (pedaços + arquivo montado), 2x para juntar
  vídeo e áudio e 2x para as informações (cada passo do ffmpeg regrava por causa do
  `+faststart`).
- **Só IPv4** (19/12/2026): o YouTube passou a recusar todo vídeo com "Sign in to confirm
  you're not a bot" na conexão do usuário. Todos os clientes do yt-dlp falhavam e
  reiniciar o roteador não resolveu. O bloqueio era só no IPv6; pelo IPv4 funcionava.
  Por isso `base_args` passa `-4`. Os cookies do navegador (`--cookies-from-browser`,
  a saída oficial do yt-dlp) foram descartados: arriscam bloquear a conta e, no Windows,
  só funcionam com o Firefox.
- A velocidade sem `-N 4` varia muito (1440p de 24 a 68 s); com ele, fica estável.

- **2.0.0** (19/12/2026): `v2.0.0-beta.4` testada pelo usuário no Windows (`.exe`) e no
  Mac, e por um amigo no Linux. Funcionou nos três, e foi lançada como `2.0.0`, sem
  mudanças no app. O README aponta para `releases/latest/download/<arquivo>`.
- **README:** as instruções do SmartScreen (Windows) e do Gatekeeper (macOS) bateram com os testes. No
  macOS 15+, o "botão direito → Abrir" não libera mais o app: é preciso ir em Ajustes do Sistema →
  Privacidade e Segurança → "Abrir Mesmo Assim". Os links usam `releases/latest/download/<arquivo>`,
  que ignora pre-releases. O antigo Script_YT-dlp não vai ganhar link para este repo: o tutorial no
  YouTube é não listado e só se chega a ele pelo GitHub.
