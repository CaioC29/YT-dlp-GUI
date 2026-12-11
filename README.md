# YT-dlp GUI

App com interface gráfica para baixar vídeos e áudios usando o [yt-dlp](https://github.com/yt-dlp/yt-dlp), feito para ser simples: cole o link, escolha o formato e clique em **Baixar**.

Esta é a nova versão do [Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp), que era um script `.bat`.

> 🚧 **Em desenvolvimento.** O app já baixa, mas ainda está em testes e não tem versão pronta para download.

## Planejado

- Um único arquivo para Windows, macOS e Linux, sem instalação
- Baixa e atualiza o yt-dlp e o ffmpeg sozinho
- Vídeo (MP4, MOV, WEBM) com escolha de qualidade, ou áudio (MP3, M4A, WAV, OPUS)
- Prévia do vídeo (miniatura, título, canal) e suporte a playlists
- Barra de progresso, cancelar e abrir a pasta ao terminar

## Rodando a partir do código

Requer Python 3.10+.

```
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r requirements.txt
.venv\Scripts\python.exe app.py
```

No macOS/Linux, use `.venv/bin/python` no lugar de `.venv\Scripts\python.exe`.
