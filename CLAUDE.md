# YT-dlp GUI

App com interface gráfica para baixar vídeos e áudios com o yt-dlp. É a v2 do
[Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp) (um `.bat` com menu), que tem
um tutorial no YouTube apontando para ele. Converse com o usuário em português.

## Migração para Rust (em andamento desde 29/12/2026)

O usuário decidiu migrar o app para Rust com Slint, na branch `prototipo-rust`, para lançar como
3.0.0. O plano, os motivos e as etapas estão em `docs/migracao-rust.md`. O resto deste arquivo
ainda descreve a versão em Python (2.0.0), que continua na raiz até a etapa 6.

**Onde paramos (30/12/2026):** etapas 1 a 4 concluídas. O app em Rust faz tudo o que a 2.0.0 faz, e
playlists, cancelamento, teclado e avisos foram testados pela janela no Windows. Ninguém viu a tela
nem baixou vídeos com ele no Mac e no Linux. A próxima é a etapa 5 (ícone novo), que precisa da
aprovação do usuário.

- **Poupe os SSDs do usuário** (pedido dele em 30/12/2026): deixe para o GitHub Actions o que
  grava muito, como o teste `installs_everything` (~250 MB de download). Aqui, use a compilação
  de desenvolvimento e gere a versão final só quando ela for necessária. Apague os dados de teste.
- `YTDLP_GUI_DIR` troca a pasta de dados do app: use nos testes, para não mexer na do usuário.
- Para testar pela janela no Windows, sem mexer no mouse: abra o app com `[link] [pasta]`, clique
  pelo nome dos botões com UI Automation (PowerShell) e tire prints com `PrintWindow`. Os menus de
  formato e qualidade não aceitam esse clique: mande teclas com `PostMessage` (Tab e setas).
  Playlists de teste: `PL6IaIsEjSbf96XFRuNccS_RuEXwNdsoEu` (4 vídeos) e
  `PLRfY4Rc-GWzhdCvSPR7aTV0PJjjiSAGMs` (8, com 2 indisponíveis).
- O colar sozinho é testado no GitHub Actions (`.github/testar_colar.ps1`), porque o teste troca o
  que está na área de transferência.
- O `gh` não está instalado. Sem login, a API do GitHub não mostra os logs do Actions, só os
  avisos (`check-runs/<id>/annotations`). Por isso o `release.yml` manda os erros de abertura
  para lá.
- Rodar: `cargo run`. Testar: `cargo test`. Versão final: `cargo build --release` (~1 a 2 min).
  O `rust-toolchain.toml` já escolhe o compilador certo (MSVC no Windows).
- `tests/comparar_com_python.py` confere se o Rust monta os mesmos comandos do yt-dlp.
- `.cargo/config.toml` embute o Visual C++ no `.exe`; `.github/conferir_dlls.ps1` confere.
- O `rfd` fica sem as opções padrão: elas exigiriam a biblioteca do Wayland no Linux.
- A licença gratuita do Slint exige o selo dele no README (etapa 6).
- O ícone novo (`assets/ytdpl_icon.svg`) mudou em 29/12/2026, a pedido do usuário: fundo azul
  `#5865f2`, seta branca e menor. O fundo mais claro para tamanhos pequenos não é mais preciso.

## Prioridades do usuário (guiam todas as decisões)

1. Simples para quem usa: um arquivo, dois cliques, sem instalar nada.
2. Leve.
3. Fácil de manter e atualizar: o usuário vem de script `.bat`, então o código deve
   ser legível, com comentários em português.
4. Funcionar em Windows, macOS e Linux.

## Decisões tomadas (e por quê)

- **Python + CustomTkinter** (empacotado com PyInstaller, ainda não feito). C#/WPF foi
  descartado por ser mais complexo e só rodar no Windows. Electron foi descartado por ser
  pesado. pywebview foi descartado porque exige HTML/CSS/JS e depende de bibliotecas do
  sistema no Linux.
- **Python 3.14** (instalado via winget, no escopo do usuário), com Tk 9.0. O 3.15 era
  novo demais para o PyInstaller.
- **Ferramentas externas baixadas pelo próprio app** na primeira execução, para a pasta
  `tools.app_data_dir()/bin` (no Windows: `%LOCALAPPDATA%\YT-dlp-GUI\bin`):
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
- **certifi** para HTTPS: no macOS, o Python empacotado não enxerga os certificados do
  sistema.

## Estrutura

- `app.py`: a janela. As cores ficam todas no topo. O trabalho demorado roda em threads,
  que mandam eventos `(tipo, dados)` para `self.events`. `_poll_events` despacha cada
  evento para `_on_<tipo>`.
- `downloader.py`: prévia (`yt-dlp -J --flat-playlist --no-playlist`), montagem do
  comando (`build_command`), leitura do progresso e tradução dos erros (`friendly_error`).
  O yt-dlp imprime linhas que o app lê: `@@P` para progresso, `@@S` para etapas de
  pós-processamento e `@@F` para o arquivo final. Os campos vêm em JSON (conversão `j`
  do modelo de saída), que escreve acentos como `í`: assim nada depende da
  codificação do sistema. Se o arquivo já existe, baixa de novo e substitui.
- `tools.py`: caminhos, downloads, extração e `process_options()`. Essa função evita a
  janela de console no Windows e cria um grupo de processos no Mac/Linux para o
  cancelamento funcionar. `restore_library_path()` desfaz o `LD_LIBRARY_PATH` que o
  PyInstaller muda no Linux (ainda não testado num Linux de verdade). O `yt-dlp.exe` (PyInstaller) ignora `PYTHONUTF8` e, no
  Windows, escreve em cp1252. O `--encoding utf-8` em `_base_command` corrige as
  mensagens e o `--print`, mas não o `--progress-template`; por isso os `@@` usam JSON.
- `updates.py`: aviso de nova versão. A cada abertura, consulta as Releases pela API do
  GitHub e, se houver uma mais nova, mostra uma faixa com um botão que abre a página da
  Release (não se atualiza sozinho). Só quem usa beta é avisado de betas. Sem internet,
  não mostra nada. A `beta.1` não tem esse aviso.
- `CHANGELOG.md`: novidades por versão, escritas para quem usa o app. O
  `.github/notas_da_versao.py` extrai a seção da versão, que vira o texto da Release.
- `settings.py`: JSON em `app_data_dir()/settings.json`.
- `assets/`: `icon.svg` (desenhado pelo usuário) e os ícones gerados a partir dele por
  `gerar_icones.py` (`icon.png`, `icon.ico`, `icon.icns`). Rode o script depois de
  mudar o SVG. Até 48 px, o script usa uma versão própria (fundo `#34333b`, seta a 82%
  e cantos mais arredondados): no original, o fundo sumia na barra de tarefas escura
  do Windows. O usuário aprovou. `app.asset()` acha a pasta também no app empacotado
  (`sys._MEIPASS`).

- `build.py`: chama o PyInstaller (`--onefile` no Windows e no Linux, `.app` no macOS;
  ícone e `assets` incluídos). O CustomTkinter já tem hook no
  pyinstaller-hooks-contrib. O `.exe` tem ~21 MB.
- `.github/workflows/release.yml`: a cada tag `v*`, compila em windows-latest,
  macos-latest (só chip Apple) e ubuntu-22.04 (glibc mais antiga, para rodar em mais
  distribuições) e cria a Release com `gh release create`. Falha, antes de compilar, se a
  tag não bater com `APP_VERSION` em `app.py` ou se faltar a seção no `CHANGELOG.md`. Também roda à mão (workflow_dispatch), só gerando os
  Artifacts, sem Release.

Rodar: `.venv\Scripts\python.exe app.py` (o venv fica fora do git; recrie com
`python -m venv .venv` e `pip install -r requirements.txt`).

## Estado (14/12/2026)

- Testado: download do yt-dlp e `-U`; detecção do ffmpeg do winget; download e extração
  do ffmpeg do gyan.dev (13 s); testes sem rede de `build_command`, `_parse_progress`,
  `friendly_error` e `looks_like_url`; e o visual da tela, com prints.
- Testado sem interface (com as funções do app), com yt-dlp 2026.12.06 e Deno 2.9.9:
  download e extração do Deno; prévia; downloads em MP4, MOV, WEBM, MP3, M4A, WAV e
  OPUS (~5 s cada para um vídeo de 19 s); nomes das etapas (batem com `STAGES`; o
  "Finalizando…" é o `MoveFiles`); e cancelamento (encerra o yt-dlp, o ffmpeg e o
  Deno, e apaga as sobras). Vídeos de teste:
  `https://www.youtube.com/watch?v=jNQXAC9IVRw` (19 s) e `aqz-KE-bpKQ` (10 min, para
  cancelar). O sistema de permissões só deixa rodar quando o usuário pede explicitamente.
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
  YouTube" (`downloader.is_unavailable`), e "Abrir pasta" abre a subpasta da playlist.
- Título com acento testado pelo usuário: o arquivo saiu certo, mas o nome na tela
  vinha quebrado ("V��deo"). Corrigido com os `@@` em JSON e testado sem interface com
  acento, emoji e japonês.
- Testado pelo usuário no Mac (15/12/2026, `v2.0.0-beta.1`): o app abriu e baixou um
  MP4, mas o QuickTime tocou só o áudio. Causa: acima de 1080p o YouTube costuma ter só
  VP9/AV1, sem H.264 (vídeo do teste: `8AB-Yu6yB_w`, 1440p). O usuário preferiu avisar
  na tela (`downloader.may_exceed_1080p` e `App._update_quality_hint`) a limitar o
  "Melhor disponível" ao H.264 ou converter depois de baixar.
- **Velocidade** (15/12/2026): o YouTube limita cada conexão (~14 MB/s no teste). Por
  isso o app usa `-N 4` e, no YouTube, prefere a versão m3u8 (em pedaços) para MP4 e MOV,
  com a mesma resolução e codec. Do clique ao fim, no vídeo `8AB-Yu6yB_w`: 1440p de 68 s
  para 25 s; 1080p de 33 s para 13 s. Com `-N 8` baixava ~35% mais rápido que com 4, mas
  ficamos com 4 para não arriscar bloqueio. WEBM e áudio não mudam.
- **Pasta temporária** (15/12/2026): o download e as conversões acontecem numa pasta
  oculta `.yt-dlp-gui-xxxxxxxx`, dentro da pasta escolhida, e o app leva só o
  arquivo pronto para fora (`_move_to_folder`). O yt-dlp nunca trabalha direto na pasta
  escolhida: ele apagava outros arquivos do mesmo vídeo (o MP4 ao baixar o MOV, o WEBM e
  imagens ao baixar áudio; acontecia até a beta.2). Fica ali, e não na pasta do app, para estar no mesmo disco (mover é
  instantâneo, até em HD externo). Ela é apagada no fim, com sucesso, erro ou
  cancelamento; sobras de mais de 24 h (app morto no meio) são apagadas no download
  seguinte.
- **Sobras do yt-dlp** (15/12/2026): o `yt-dlp.exe` se descompacta (~30 MB, `_MEIxxxx`) na
  pasta temporária e, ao ser encerrado à força no cancelamento, não apagava. Agora
  `tools.private_temp()` dá a cada execução uma pasta em `app_data_dir()/temp`, apagada no
  fim (inclui o cache do Deno, `DENO_DIR`). Toda execução nova do yt-dlp deve usá-la.
- **Gravação em disco** (medida em 15/12/2026): ~6x o tamanho do vídeo em MP4 (5,4 GB para
  900 MB), igual na beta.2. São 2x para baixar (pedaços + arquivo montado), 2x para juntar
  vídeo e áudio e 2x para as informações (cada passo do ffmpeg regrava por causa do
  `+faststart`).
- **Só IPv4** (19/12/2026): o YouTube passou a recusar todo vídeo com "Sign in to confirm
  you're not a bot" na conexão do usuário. Todos os clientes do yt-dlp falhavam e
  reiniciar o roteador não resolveu. O bloqueio era só no IPv6; pelo IPv4 funcionava.
  Por isso `_base_command` passa `-4`. Os cookies do navegador (`--cookies-from-browser`,
  a saída oficial do yt-dlp) foram descartados: arriscam bloquear a conta e, no Windows,
  só funcionam com o Firefox.
- A velocidade sem `-N 4` varia muito (1440p de 24 a 68 s); com ele, fica estável.

- **2.0.0** (19/12/2026): `v2.0.0-beta.4` testada pelo usuário no Windows (`.exe`) e no
  Mac, e por um amigo no Linux. Funcionou nos três, e foi lançada como `2.0.0`, sem
  mudanças no app. O README aponta para `releases/latest/download/<arquivo>`.

## Próximos passos

1. ~~Teste completo e correções~~ (feito em 14/12/2026).
2. ~~GitHub Actions~~: feito em 14/12/2026 (`build.py` e `release.yml`). A primeira
   execução manual passou nos três sistemas. Primeira Release: `v2.0.0-beta.1`, como
   pre-release (tags com hífen saem assim). O `.exe` foi testado. O usuário vai testar
   o macOS no Mac dele e um amigo vai testar o Linux; depois disso, lançar a `2.0.0`.
3. ~~Ícone do app~~ (feito em 14/12/2026).
4. ~~Aviso de nova versão do app~~ (feito em 15/12/2026, entra na `2.0.0-beta.2`).
5. README com instruções para o aviso do SmartScreen (Windows) e do Gatekeeper (macOS),
   já que o app não é assinado: feito em 14/12/2026. No macOS 15+, o "botão direito →
   Abrir" não libera mais o app: é preciso ir em Ajustes do Sistema → Privacidade e
   Segurança → "Abrir Mesmo Assim". As instruções bateram com os testes no Mac e no
   Linux (19/12/2026). O antigo Script_YT-dlp não vai ganhar link para este repo: o
   tutorial no YouTube é não listado e só se chega a ele pelo GitHub.
6. ~~README apontando para `releases/latest/download/<arquivo>`~~ (feito na `2.0.0`,
   19/12/2026; o "latest" ignora pre-releases).
7. **Ícone novo** (desenhado pelo usuário em 19/12/2026, depois da `2.0.0`): está em
   `assets/ytdpl_icon.svg`, ainda fora do git. O usuário decidiu deixá-lo para a próxima
   versão com novidades, em vez de lançar uma 2.0.1 só com ele. Até lá, não envie o
   ícone para o GitHub, porque o README já mostraria o ícone novo enquanto o app ainda
   tem o antigo. Quando for usar: ele vira o `icon.svg`, e o `gerar_icones.py` precisa
   aprender a desenhar traços (`stroke`, `stroke-width` 177, pontas e junções
   arredondadas), porque hoje só preenche formas. Gere os ícones e mostre ao usuário
   como ficam nos tamanhos pequenos (a versão até 48 px foi calibrada para o ícone
   antigo).
