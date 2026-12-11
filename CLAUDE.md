# YT-dlp GUI

App com interface gráfica para baixar vídeos e áudios com o yt-dlp. É a v2 do
[Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp) (um `.bat` com menu), que tem
um tutorial no YouTube apontando para ele. Converse com o usuário em português.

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
  - **QuickJS-NG** (~2 MB, github.com/quickjs-ng/quickjs): o YouTube exige um
    interpretador de JavaScript (EJS) para o yt-dlp funcionar. Ele é passado com
    `--js-runtimes quickjs:<caminho>`. Foi escolhido no lugar do Deno (~44 MB), que é o
    recomendado pelo yt-dlp, por ser leve. Precisa ser a versão 0.12 ou mais nova (as
    anteriores são muito lentas). Se ficar lento na prática, trocar pelo Deno.
- **certifi** para HTTPS: no macOS, o Python empacotado não enxerga os certificados do
  sistema.

## Estrutura

- `app.py`: a janela. As cores ficam todas no topo. O trabalho demorado roda em threads,
  que mandam eventos `(tipo, dados)` para `self.events`. `_poll_events` despacha cada
  evento para `_on_<tipo>`.
- `downloader.py`: prévia (`yt-dlp -J --flat-playlist --no-playlist`), montagem do
  comando (`build_command`), leitura do progresso e tradução dos erros (`friendly_error`).
  O yt-dlp imprime linhas que o app lê: `@@P` para progresso, `@@S` para etapas de
  pós-processamento e `@@F` para o arquivo final.
- `tools.py`: caminhos, downloads, extração e `process_options()`. Essa função evita a
  janela de console no Windows, força UTF-8 e cria um grupo de processos no
  Mac/Linux para o cancelamento funcionar.
- `settings.py`: JSON em `app_data_dir()/settings.json`.

Rodar: `.venv\Scripts\python.exe app.py` (o venv fica fora do git; recrie com
`python -m venv .venv` e `pip install -r requirements.txt`).

## Estado (10/12/2026)

- Testado: download do yt-dlp e `-U`; detecção do ffmpeg do winget; download e extração
  do ffmpeg do gyan.dev (13 s); testes sem rede de `build_command`, `_parse_progress`,
  `friendly_error` e `looks_like_url`; e o visual da tela, com prints.
- Testado sem interface (com as funções do app), com yt-dlp 2026.12.06 e QuickJS-NG
  0.18: prévia; downloads em MP4, MOV, WEBM, MP3, M4A, WAV e OPUS; nomes das etapas
  (batem com `STAGES`; o "Finalizando…" é o `MoveFiles`); e cancelamento (encerra o
  yt-dlp, o ffmpeg e o qjs, e apaga as sobras). Vídeos de teste:
  `https://www.youtube.com/watch?v=jNQXAC9IVRw` (19 s) e `aqz-KE-bpKQ` (10 min, para
  cancelar). O sistema de permissões só deixa rodar quando o usuário pede explicitamente.
- **O QuickJS leva ~8 s por vídeo** para resolver o desafio do YouTube, sem cache entre
  execuções. Por isso a prévia usa `--extractor-args youtube:player_skip=js`
  (10 s → 2,7 s, mesmos dados). No download não dá para pular.
- **Ainda não testado:** playlist, título com acento num arquivo real e o fluxo pela
  janela (clicando).

## Próximos passos

1. Teste completo (acima) e correções.
2. GitHub Actions: compilar com PyInstaller em windows-latest, macos-latest e
   ubuntu-latest a cada tag `v*` e publicar a Release.
3. Ícone do app.
4. Aviso de nova versão do app (consultar as releases do GitHub).
5. README com instruções para o aviso do SmartScreen (Windows) e do Gatekeeper (macOS),
   já que o app não é assinado. No antigo Script_YT-dlp, adicionar um link para este repo.
