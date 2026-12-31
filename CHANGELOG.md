# Novidades de cada versão

<!--
Como usar: antes de lançar uma versão, crie uma seção no topo com o título
"## número da versão" (igual à version do Cargo.toml). O GitHub Actions copia o
texto da seção para a página da Release. Escreva para quem usa o app.
-->

## 3.0.0-beta.2

### Novidades

- No Windows, o ícone na barra de tarefas mostra o andamento do download. No Mac e no Linux, a porcentagem aparece no título da janela.
- Quando o download termina e você está em outra janela, o app avisa: no Windows, o ícone da barra de tarefas fica destacado.
- Para baixar o mesmo vídeo em outro formato, basta mudar o formato: o botão Baixar volta, sem precisar colar o link de novo.
- O app abre com o tamanho de janela que você deixou da última vez.

### Correções

- Dava para deixar a janela tão pequena que o conteúdo sumia. Agora ela tem um tamanho mínimo e, se algo não couber, dá para rolar.
- Em tela cheia, os botões e campos ficavam esticados. Agora o conteúdo fica no centro e tudo aumenta junto com a janela, enquanto você a redimensiona.
- O app colava sozinho o caminho de um arquivo copiado, como se fosse um link. Agora só cola links da internet.
- O botão Colar apagava o link do campo quando não havia texto copiado (por exemplo, com uma imagem). Agora ele avisa e mantém o link.

### Melhorias

- Sem o logo e o nome do app no topo, que a barra de título já mostra. O número da versão também foi para lá.
- Tela mais clara de ler: o azul cheio ficou só para o botão principal, os títulos se destacam e os campos têm contorno.
- Leitores de tela informam se está em Vídeo ou Áudio e foram preparados para avisar sobre o andamento do download e erros no link.
- Se o link estiver vazio ou errado, o app explica o que fazer, já na hora de colar.
- Os menus mostram qual opção está escolhida.
- Pastas com o caminho longo mostram o final, que é a parte que importa.
- O app confere se os componentes que ele baixa (yt-dlp, ffmpeg e Deno) chegaram inteiros e sem alteração.
- Trocar de link rápido interrompe a prévia anterior, em vez de deixá-la rodando à toa.
- Textos e botões mais fáceis de enxergar, e a barra de progresso some quando o download é cancelado ou falha.

## 3.0.0-beta.1

Versão de teste. O app foi refeito em outra linguagem (Rust) e ficou mais leve, com a mesma tela e os mesmos recursos da 2.0.0. Suas configurações continuam valendo, e ele usa os componentes que já foram baixados.

### Novidades

- Abre quase na hora: num PC com Windows 11, em cerca de 0,1 segundo (a 2.0.0 levava cerca de 1).
- Usa cerca de um terço da memória, e o arquivo do Windows tem menos da metade do tamanho (10 MB).
- Ícone novo.
- Dá para usar os botões e menus pelo teclado, com Tab, Enter e as setas.
- No Linux, se faltar uma biblioteca do sistema, o app explica qual é em vez de fechar sem aviso.

### Melhorias

- Em algumas conexões, a preparação da primeira vez podia levar vários minutos. Agora o app usa o caminho mais rápido.

## 2.0.0

Primeira versão estável do YT-dlp GUI, a nova versão do [Script_YT-dlp](https://github.com/CaioC29/Script_YT-dlp). Agora o app foi testado no Windows, no macOS e no Linux.

Em relação à 2.0.0-beta.4, nada mudou no app. Se você já usa a beta.4, não precisa baixar de novo, mas a 2.0.0 deixa de avisar sobre as próximas versões de teste (beta).

- Vídeo em MP4, MOV ou WEBM, com escolha de qualidade (até 4K)
- Áudio em MP3, M4A, WAV ou OPUS, com capa e informações da música
- Playlists inteiras, numa pasta com o nome da playlist
- Prévia do link, barra de progresso, cancelamento e aviso de versão nova
- Não precisa instalar nada: na primeira vez, o app baixa sozinho o que precisa

## 2.0.0-beta.4

### Correções

- Em algumas conexões, o YouTube recusava todos os vídeos com o aviso "O YouTube pediu uma verificação anti-robô". O bloqueio era só no IPv6, então o app agora se conecta ao YouTube pelo IPv4. Isso vale só para o app: o resto do computador não muda, e nenhuma conta é usada.
- Ao colar um link novo depois de um download, o botão "Baixar outro" apagava o link colado. Agora, ao mudar o link, o resultado do download anterior some e o botão "Baixar" volta na hora.

## 2.0.0-beta.3

### Melhorias

- Downloads do YouTube em MP4 e MOV bem mais rápidos: o app agora baixa o vídeo em 4 partes ao mesmo tempo. Nos nossos testes, um vídeo de 9 minutos em 1080p, que levava de 23 a 33 segundos, agora leva cerca de 13.
- Os arquivos temporários do download não aparecem mais na sua pasta: só o arquivo pronto.
- Mensagens de erro mais claras quando o vídeo não está disponível ou quando não dá para salvar na pasta escolhida.

### Correções

- Baixar o mesmo vídeo em outro formato podia apagar o arquivo anterior (por exemplo, o MP4 sumia ao baixar o MOV). Agora cada formato fica na pasta.
- Cancelar um download deixava cerca de 30 MB de arquivos do yt-dlp na pasta temporária do sistema. Agora o app apaga tudo.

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
