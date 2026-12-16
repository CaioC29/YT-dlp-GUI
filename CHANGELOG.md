# Novidades de cada versão

<!--
Como usar: antes de lançar uma versão, crie uma seção no topo com o título
"## número da versão" (igual ao APP_VERSION do app.py). O GitHub Actions copia o
texto da seção para a página da Release. Escreva para quem usa o app.
-->

## 2.0.0-beta.2

### Novidades

- O app avisa quando sai uma versão nova e leva você até a página de download.
- Ícone novo.
- Aviso ao escolher uma qualidade acima de 1080p em MP4: esses vídeos podem não abrir no QuickTime (Mac).

### Correções

- Linux: o app não passa mais as próprias bibliotecas para os outros programas que abre, o que podia fazer o ffmpeg ou o navegador falharem.

## 2.0.0-beta.1

Primeira versão de teste do YT-dlp GUI, o sucessor do [Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp), agora com janela e sem precisar instalar nada.

- Vídeo em MP4, MOV ou WEBM, com escolha de qualidade.
- Áudio em MP3, M4A, WAV ou OPUS.
- Playlists inteiras, salvas numa pasta com o nome da playlist.
- Prévia do link, com miniatura, título, canal e duração.
- Barra de progresso e botão de cancelar.
- O app baixa sozinho o que precisa (yt-dlp, ffmpeg e Deno) e mantém o yt-dlp atualizado.
- Para Windows, macOS (chip Apple) e Linux.
