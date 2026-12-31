# Migração para Rust (versão 3.0.0)

Decidido em 29/12/2026, depois de um protótipo. Este documento diz o que vai ser feito e por quê.

## Por que

O app fica mais leve e abre quase na hora. Medido num PC com Windows 11:

| | Python (2.0.0) | Rust (protótipo) |
|---|---|---|
| Do clique até a tela desenhada | ~1,06 s | ~0,08 s |
| Memória | 69 MB | 22 MB |
| Tamanho do `.exe` | 22,1 MB | 9,8 MB |

A velocidade do download não muda, porque quem baixa é o yt-dlp. O preço é um código mais
detalhado do que o Python.

## Objetivo

A 3.0.0 faz **tudo o que a 2.0.0 faz**, com a mesma tela e o ícone novo. Quem já usa o app só
percebe que ele ficou mais rápido.

- Continua sendo um arquivo só (no Mac, um `.app`), sem instalar nada.
- Aproveita a pasta do app que já existe: mesmas ferramentas e mesmo `settings.json`, com os
  mesmos campos. Dá para voltar à 2.0.0 sem perder nada.
- Os arquivos da Release mantêm os nomes, para os links do README e o aviso de versão nova
  continuarem funcionando.

**Fora desta migração:** recursos novos, Mac com chip Intel, assinatura digital e atualização
automática do app ou do Deno.

**Seria um fracasso se:** algo que funciona hoje parasse de funcionar, o app apagasse arquivos do
usuário, ou o código ficasse difícil de ler.

## Caminhos avaliados

- **Slint (escolhido).** A tela fica num arquivo próprio e legível (`.slint`), e o protótipo
  ficou quase igual ao app atual. A licença gratuita exige mostrar o selo do Slint: ele fica no
  README e na página de cada Release.
- **egui.** Também é leve, mas mistura a tela com a lógica e exigiria mais trabalho para chegar
  ao mesmo visual.
- **Tauri.** Usa HTML/CSS/JS e depende do WebKitGTK no Linux. São os motivos que já tinham
  descartado o pywebview.
- **Continuar em Python.** É mais simples de manter, mas sem os ganhos acima.

## Como vai ficar

```
Cargo.toml         nome, versão e bibliotecas (no lugar do requirements.txt)
build.rs           compila a tela e põe o ícone no .exe
ui/window.slint    a tela, com as cores no topo
src/main.rs        liga a tela ao resto
src/window.rs      tamanho da janela
src/preview.rs     prévia do link e miniatura
src/downloader.rs  comando do yt-dlp e progresso
src/text.rs        textos da tela e tradução dos erros
src/link.rs        perguntas sobre o link colado
src/tools.rs       baixa e atualiza o yt-dlp, o ffmpeg e o Deno
src/settings.rs    lê e salva as configurações
src/updates.rs     aviso de versão nova
```

- Durante a migração, os arquivos tinham os mesmos nomes e papéis dos em Python, para comparar. Na
  beta.2, o código foi reorganizado. Os comentários são em português, e o que for próprio do Rust é
  explicado onde aparece.
- A versão passa a ficar só no `Cargo.toml`.
- O `assets/gerar_icones.py` continua em Python: só roda quando o desenho muda.
- O código em Python sai no fim. Ele continua guardado na tag `v2.0.0`.

## Cuidados já conhecidos

- **Windows sem o Visual C++:** o protótipo depende do `VCRUNTIME140.dll`, que nem todo Windows
  tem. O `.exe` precisa levar essa parte dentro dele (`crt-static`), e isso será conferido na
  lista de DLLs.
- **macOS e Linux:** o protótipo só rodou no Windows. Por isso, compilar nos três sistemas vem
  logo no começo.
- **Linux com X11:** sem a biblioteca `libxkbcommon-x11`, o app fecha sozinho ao abrir, sem
  explicar. Confirmado no GitHub Actions, que não tem interface gráfica. Ela costuma vir com o
  sistema. O app avisa quando ela falta, e o README deve citá-la.
- **IPv6 lento:** na conexão do autor, o site do ffmpeg levou 9 minutos pelo IPv6 e segundos pelo
  IPv4. O app tenta o IPv4 primeiro e usa o IPv6 só se ele falhar (`tools::http_get`).
- **`.app` do Mac:** o PyInstaller montava sozinho. Agora um script pequeno faz isso, incluindo a
  assinatura local (`codesign -s -`), que não substitui a paga.
- **Tudo o que o CLAUDE.md registra como aprendido** vale aqui: só IPv4, `-N 4`, pasta temporária
  oculta, limpeza das sobras e mensagens em JSON.
- **Teclado:** os botões precisam funcionar com Tab e Enter.

## Etapas

Cada etapa termina com o app compilando e os testes passando.

1. **Base** (feita em 30/12/2026): o protótipo vira o projeto na raiz, com o `crt-static` e o GitHub Actions
   compilando e testando nos três sistemas.
2. **Ferramentas** (feita em 30/12/2026): baixar, extrair e atualizar o yt-dlp, o ffmpeg e o Deno.
3. **Download completo** (feita em 30/12/2026): playlists, com os avisos de vídeos indisponíveis.
4. **Resto da tela** (feita em 30/12/2026): configurações, colar sozinho, aviso do QuickTime, aviso de versão nova e
   teclado.
5. **Ícone novo** (feita em 30/12/2026): o `gerar_icones.py` aprende a desenhar traços. O autor do app aprovou os
   tamanhos pequenos.
6. **Fechamento** (feita em 30/12/2026): remover o Python e atualizar README, CHANGELOG e CLAUDE.md.
7. **Betas:** `v3.0.0-beta.1` testada no Windows, no Mac e no Linux. Só depois disso, juntar na
   `main` e lançar a `3.0.0`.

## Como vamos saber que está certo

- **Testes automáticos** para comando, progresso, erros, links, versões e configurações, rodando
  nos três sistemas a cada envio.
- **Comparação com o Python:** antes de o Python sair, 28 comandos do yt-dlp foram comparados e
  saíram idênticos, inclusive com playlists. As opções importantes agora têm um teste próprio.
- **Testes de verdade pela janela:** todos os formatos, playlist, acentos e emoji, cancelar,
  fechar no meio, pasta sem permissão e primeira abertura sem nenhuma ferramenta (numa pasta de
  teste, sem mexer na do usuário).
