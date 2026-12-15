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

> 🚧 **Em desenvolvimento.** O app já funciona, mas ainda não tem uma versão pronta para baixar. Por enquanto, dá para rodar a partir do código (veja abaixo).

## Recursos

- **Vídeo** em MP4, MOV ou WEBM, com escolha de qualidade (até 4K)
- **Áudio** em MP3, M4A, WAV ou OPUS, com capa e informações da música (o WAV não guarda capa)
- **Playlists**: baixa todos os vídeos numa pasta com o nome da playlist
- **Prévia** do link, com miniatura, título, canal e duração
- Barra de progresso, botão de cancelar e atalho para abrir a pasta ao terminar
- Cola sozinho o link que você copiou
- Lembra suas escolhas (formato, qualidade, pasta) para a próxima vez

Na primeira vez que é aberto, o app baixa sozinho o que precisa (yt-dlp, ffmpeg e Deno) e, depois disso, mantém o yt-dlp atualizado. Não precisa instalar nada.

## Rodando a partir do código

Requer Python 3.10 ou mais novo.

```
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r requirements.txt
.venv\Scripts\python.exe app.py
```

No macOS e no Linux, use `.venv/bin/python` no lugar de `.venv\Scripts\python.exe`.
