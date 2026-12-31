//! A internet: baixar arquivos e conferir se chegaram inteiros.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::config::IpFamily;
use ureq::{Body, ResponseExt, http::Response};

use crate::Result;

/// Abre um endereço da internet para leitura. Desiste se ficar 30 segundos sem resposta.
///
/// Tenta primeiro pelo IPv4: em algumas operadoras, o IPv6 é muito mais lento (em 12/2026, o
/// ffmpeg levou 9 minutos pelo IPv6 e 10 segundos pelo IPv4, na mesma casa). O IPv6 fica para
/// quando o IPv4 não funciona, porque há redes que só têm ele.
pub fn http_get(url: &str) -> Result<Response<Body>, ureq::Error> {
    match http_get_by(url, IpFamily::Ipv4Only) {
        // O site respondeu com um erro (ex.: 404): tentar por outro caminho não muda nada
        Err(error) if !matches!(error, ureq::Error::StatusCode(_)) => http_get_by(url, IpFamily::Any),
        result => result,
    }
}

fn http_get_by(url: &str, family: IpFamily) -> Result<Response<Body>, ureq::Error> {
    const LIMIT: Option<Duration> = Some(Duration::from_secs(30));
    ureq::get(url)
        .config()
        .ip_family(family)
        .user_agent("YT-dlp-GUI")
        .timeout_connect(LIMIT)
        .timeout_recv_response(LIMIT)
        .timeout_per_read(LIMIT) // vale para cada pedaço, não para o download inteiro
        .build()
        .call()
}

pub struct Downloaded {
    pub url: String, // o endereço final, depois dos redirecionamentos
    pub sha256: String,
}

/// Baixa para um arquivo, contando quantos bytes já vieram e o total (None se não souber).
pub fn download_file(url: &str, dest: &Path, on_progress: impl Fn(u64, Option<u64>)) -> Result<Downloaded> {
    let response = http_get(url)?;
    let url = response.get_uri().to_string();
    let body = response.into_body();
    let total = body.content_length();
    let mut reader = body.into_reader();
    let mut file = File::create(dest)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut done = 0;
    let mut hasher = Sha256::new();
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        hasher.update(&buffer[..count]);
        done += count as u64;
        on_progress(done, total);
    }
    if total.is_some_and(|total| done != total) {
        return Err("O download foi interrompido.".into());
    }
    let sha256 = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(Downloaded { url, sha256 })
}

/// O código SHA-256 que o site publica para um arquivo. Se ele chegou diferente, o código muda.
///
/// None = o site não publica (mais) o código. Uma falha passageira, da internet ou do site, é um erro:
/// assim o app não instala sem conferir só porque algo caiu nessa hora.
pub fn published_sha256(checksums_url: &str, file: &str) -> Result<Option<String>> {
    let mut retries = 2;
    loop {
        match http_get(checksums_url).and_then(|mut response| response.body_mut().read_to_string()) {
            Ok(text) => return Ok(find_sha256(&text, file)),
            Err(ureq::Error::StatusCode(404 | 410)) => return Ok(None), // não existe (mais)
            Err(error) if retries == 0 => return Err(error.into()),
            Err(_) => thread::sleep(Duration::from_secs(1)), // pode ser só um tropeço
        }
        retries -= 1;
    }
}

/// Acha o código na lista do site. Se só houver um, é ele; senão, é o da linha com o nome do arquivo.
fn find_sha256(list: &str, file: &str) -> Option<String> {
    let codes = |text| {
        str::split_whitespace(text).filter(|word| word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let text = if codes(list).count() == 1 {
        list
    } else {
        list.lines().find(|line| line.split_whitespace().last() == Some(file))?
    };
    codes(text).next().map(str::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_published_code() {
        let (a, b) = ("a1".repeat(32), "b2".repeat(32));
        let list = format!("{a}  yt-dlp\n{b}  yt-dlp.exe\n");
        assert_eq!(find_sha256(&list, "yt-dlp.exe"), Some(b.clone()));
        assert_eq!(find_sha256(&list, "outro"), None);
        assert_eq!(find_sha256(&a, "qualquer"), Some(a)); // o arquivo só tem o código
        let windows = format!("Algorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\deno.zip", b.to_uppercase());
        assert_eq!(find_sha256(&windows, "deno.zip"), Some(b));
        assert_eq!(find_sha256("<html>não achei</html>", "deno.zip"), None);
    }

    /// Sem o código no site, o app segue sem conferir. Se foi a internet que falhou, não.
    #[test]
    fn does_not_skip_the_check_when_the_internet_fails() {
        // Um site de mentira, neste computador, que dá sempre a mesma resposta
        fn answer(response: &'static str) -> Result<Option<String>> {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/codigo", server.local_addr().unwrap());
            thread::spawn(move || {
                for mut connection in server.incoming().flatten() {
                    let _ = connection.read(&mut [0; 1024]);
                    let _ = connection.write_all(response.as_bytes());
                }
            });
            published_sha256(&url, "arquivo").map_err(|error| error.to_string().into())
        }
        assert_eq!(answer("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").unwrap(), None);
        assert!(answer("").is_err()); // a conexão caiu
        assert!(answer("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n").is_err()); // só instável
    }
}
