<p align="center">
  <img src="assets/icon.png" alt="Ícone do YT-dlp GUI" width="128">
</p>

<h1 align="center">YT-dlp GUI</h1>

<p align="center">
  Baixe vídeos e músicas em poucos cliques: cole o link, escolha o formato e clique em <b>Baixar</b>.
</p>

<p align="center">
  Windows · macOS · Linux
</p>

---

App com interface gráfica para o [yt-dlp](https://github.com/yt-dlp/yt-dlp). É a nova versão do [Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp), que era um script `.bat`.

## Download

Clique no arquivo do seu sistema para baixar a versão mais recente:

| Sistema | Arquivo |
|---|---|
| Windows 10 ou 11 | [`YT-dlp-GUI-Windows.exe`](https://github.com/CaioC29/YT-dlp-GUI/releases/latest/download/YT-dlp-GUI-Windows.exe) |
| macOS (Macs com chip Apple, M1 em diante) | [`YT-dlp-GUI-macOS.zip`](https://github.com/CaioC29/YT-dlp-GUI/releases/latest/download/YT-dlp-GUI-macOS.zip) |
| Linux | [`YT-dlp-GUI-Linux`](https://github.com/CaioC29/YT-dlp-GUI/releases/latest/download/YT-dlp-GUI-Linux) |

As novidades de cada versão estão no [CHANGELOG](CHANGELOG.md), e todas as versões ficam na página de [Releases](https://github.com/CaioC29/YT-dlp-GUI/releases). Se encontrar algum problema, [abra uma issue](https://github.com/CaioC29/YT-dlp-GUI/issues).

Não precisa instalar: é só abrir. Na primeira vez, o app baixa sozinho o que precisa, então demora um pouco mais.

### Avisos ao abrir pela primeira vez

O app é gratuito e não tem a "assinatura digital" paga da Microsoft e da Apple, então o sistema avisa que não conhece o programa. Isso é normal; para abrir:

**Windows:** se aparecer *"O Windows protegeu o computador"*, clique em **Mais informações** e depois em **Executar assim mesmo**.

**macOS:**
1. Descompacte o `.zip` (dois cliques) e arraste o **YT-dlp-GUI** para a pasta **Aplicativos**.
2. Abra o app. Vai aparecer um aviso de que ele não pode ser aberto; clique em **OK** (ou **Concluído**).
3. Abra **Ajustes do Sistema → Privacidade e Segurança**, role até o fim e clique em **Abrir Mesmo Assim** ao lado do YT-dlp-GUI. Confirme com sua senha.

Isso só é preciso na primeira vez. Se o macOS disser que o app *"está danificado"*, abra o **Terminal** e rode `xattr -cr /Applications/YT-dlp-GUI.app`.

**Linux:** o arquivo precisa de permissão para rodar. No terminal, na pasta do arquivo, rode `chmod +x YT-dlp-GUI-Linux` e depois `./YT-dlp-GUI-Linux` (ou, nas propriedades do arquivo, marque *"Permitir executar como programa"*). Se o app avisar que falta a biblioteca `libxkbcommon-x11`, instale-a pelo gerenciador de pacotes (no Ubuntu e no Debian, `sudo apt install libxkbcommon-x11-0`).

## Recursos

- **Vídeo** em MP4, MOV ou WEBM, com escolha de qualidade (até 4K)
- **Áudio** em MP3, M4A, WAV ou OPUS, com capa e informações da música (o WAV não guarda capa)
- **Playlists**: baixa todos os vídeos numa pasta com o nome da playlist
- **Prévia** do link, com miniatura, título, canal e duração
- Barra de progresso, botão de cancelar e atalho para abrir a pasta ao terminar
- Cola sozinho o link que você copiou
- Lembra suas escolhas (formato, qualidade, pasta) para a próxima vez
- Funciona também pelo teclado (Tab, Enter e setas)
- Avisa quando sai uma versão nova do app

Na primeira vez que é aberto, o app baixa sozinho o que precisa (yt-dlp, ffmpeg e Deno) e, depois disso, mantém o yt-dlp atualizado. Não precisa instalar nada.

## Rodando a partir do código

O app é feito em [Rust](https://www.rust-lang.org/pt-BR), com a tela em [Slint](https://slint.dev). Instale o Rust pelo [rustup](https://rustup.rs) e, na pasta do projeto, rode:

```
cargo run
```

Para gerar o executável final, use `cargo build --release`: ele fica em `target/release`.

- **Windows:** o instalador do Rust também pede as ferramentas de compilação do Visual Studio.
- **Linux:** instale antes o pacote de desenvolvimento do fontconfig (no Ubuntu e no Debian, `sudo apt install libfontconfig-dev`).

---

<p align="center">
  <a href="https://slint.dev">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/MadeWithSlint-logo-dark.png">
      <img src="assets/MadeWithSlint-logo-light.png" alt="#MadeWithSlint" height="80">
    </picture>
  </a>
</p>
