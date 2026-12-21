//! Manda ao nosso servidor, pela ponte, as peças do corpo do personagem depois de uma
//! compra, assinadas com a chave do jogador no FasterMP (`identity.key`, a mesma que o
//! servidor já conhece). A chave nunca sai deste PC: só a assinatura vai.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use crate::assinar;

/// A porta da ponte para isto (ponte.py, PONTE_HTTP_PORTA).
const PORTA: u16 = 30125;

/// O começo de um PKCS#8 de Ed25519 como o FasterMP grava (83 bytes).
const CABECA: [u8; 16] = [0x30, 0x51, 0x02, 0x01, 0x01, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];

pub struct Chave {
    semente: [u8; 32],
    pub publica: String,
}

/// A pasta de dados do FasterMP, ao lado da nossa.
fn pasta_do_fastermp(nossa: &Path) -> Option<std::path::PathBuf> {
    Some(nossa.parent()?.join("sixm"))
}

pub fn chave(nossa: &Path) -> Result<Chave, &'static str> {
    let arquivo = pasta_do_fastermp(nossa).ok_or("sem pasta do FasterMP")?.join("identity.key");
    let b = std::fs::read(arquivo).map_err(|_| "sem identity.key")?;
    if b.len() != 83 || b[..16] != CABECA || b[48..51] != [0x81, 0x21, 0x00] {
        return Err("identity.key num formato desconhecido");
    }
    let semente: [u8; 32] = b[16..48].try_into().map_err(|_| "chave curta")?;
    let publica: [u8; 32] = b[51..83].try_into().map_err(|_| "chave curta")?;
    if assinar::publica(&semente) != publica {
        return Err("a chave pública do arquivo não confere");
    }
    Ok(Chave { semente, publica: assinar::hex(&publica) })
}

/// Para onde mandar: `ponte.txt` na nossa pasta (`host:porta`), senão o servidor em que
/// o jogo entrou por último, na porta da ponte.
pub fn destino(nossa: &Path) -> Option<String> {
    if let Ok(t) = std::fs::read_to_string(nossa.join("ponte.txt")) {
        let t = t.trim();
        if !t.is_empty() {
            return Some(t.to_owned());
        }
    }
    let ultimo = std::fs::read_to_string(pasta_do_fastermp(nossa)?.join("last-server.txt")).ok()?;
    let endereco = ultimo.split_whitespace().next()?;
    let (host, _) = endereco.rsplit_once(':')?;
    Some(format!("{host}:{PORTA}"))
}

/// O texto assinado: muda o formato só junto com a ponte.
pub fn mensagem(publica: &str, quando_ms: u64, pecas: &[String]) -> String {
    format!("leonida-visual\n{publica}\n{quando_ms}\n{}", pecas.join(","))
}

pub fn agora_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Um POST à ponte (espera a resposta: chame numa thread): (linha de status, corpo).
fn post(destino: &str, caminho: &str, corpo: &str) -> Result<(String, String), String> {
    let endereco = destino.to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("endereço vazio")?;
    let mut s = TcpStream::connect_timeout(&endereco, Duration::from_secs(4)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(6))).ok();
    s.set_write_timeout(Some(Duration::from_secs(6))).ok();
    let host = destino.rsplit_once(':').map_or(destino, |(h, _)| h);
    let pedido = format!(
        "POST {caminho} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corpo}",
        corpo.len()
    );
    s.write_all(pedido.as_bytes()).map_err(|e| e.to_string())?;
    let mut resposta = Vec::new();
    let _ = s.take(4096).read_to_end(&mut resposta);
    let texto = String::from_utf8_lossy(&resposta);
    let status = texto.lines().next().unwrap_or("").to_owned();
    let corpo = texto.split("\r\n\r\n").nth(1).unwrap_or("").trim().to_owned();
    Ok((status, corpo))
}

/// Manda (espera a resposta: chame numa thread). Devolve a primeira linha da resposta.
/// LEONIDA 20/12 (0.11.4): `categorias` ("item:categoria,..."), fora da assinatura.
pub fn enviar(destino: &str, chave: &Chave, pecas: &[String], categorias: &str) -> Result<String, String> {
    let quando = agora_ms();
    let assinatura = assinar::hex(&assinar::assinar(&chave.semente, mensagem(&chave.publica, quando, pecas).as_bytes()));
    let lista: Vec<String> = pecas.iter().map(|p| format!("\"{p}\"")).collect();
    let corpo = format!(
        "{{\"chave\":\"{}\",\"quando\":{quando},\"pecas\":[{}],\"assinatura\":\"{assinatura}\",\"categorias\":\"{categorias}\"}}",
        chave.publica,
        lista.join(",")
    );
    let (status, corpo) = post(destino, "/leonida/visual", &corpo)?;
    Ok(format!("{status} {corpo}"))
}

/// Um número de um JSON simples de uma linha (`"campo": 123`).
fn numero(json: &str, campo: &str) -> Option<i64> {
    let depois = json.split(&format!("\"{campo}\":")).nth(1)?.trim_start();
    let fim = depois.find(|c: char| !(c == '-' || c.is_ascii_digit())).unwrap_or(depois.len());
    depois[..fim].parse().ok()
}

fn texto(json: &str, campo: &str) -> Option<String> {
    let depois = json.split(&format!("\"{campo}\":")).nth(1)?.trim_start().strip_prefix('"')?;
    Some(depois[..depois.find('"')?].to_owned())
}

/// O corpo assinado de saldo/gasto: muda o formato só junto com a ponte (`ler_assinado`).
fn assinado(chave: &Chave, tipo: &str, quando: u64, extras: &[(&str, i64)]) -> String {
    let mut msg = format!("leonida-{tipo}\n{}\n{quando}", chave.publica);
    for (_, v) in extras {
        msg.push_str(&format!("\n{v}"));
    }
    let assinatura = assinar::hex(&assinar::assinar(&chave.semente, msg.as_bytes()));
    let mut corpo = format!("{{\"chave\":\"{}\",\"quando\":{quando},\"assinatura\":\"{assinatura}\"", chave.publica);
    for (k, v) in extras {
        corpo.push_str(&format!(",\"{k}\":{v}"));
    }
    corpo.push('}');
    corpo
}

/// O dinheiro do personagem em jogo, como o servidor o tem.
pub struct SaldoDoServidor {
    pub personagem: String,
    pub carteira: i64,
    pub banco: i64,
    /// Gastos já mandados que o servidor ainda não descontou.
    pub pendentes: i64,
    /// LEONIDA 20/12 (plano 013): armas que o servidor mandou pôr na mão agora (o personagem
    /// usou o item no inventário e a plataforma não entrega essa arma).
    pub armas: Vec<u32>,
}

/// O saldo do servidor; `Ok(None)` quando não há personagem em jogo com esta chave.
pub fn pedir_saldo(destino: &str, chave: &Chave) -> Result<Option<SaldoDoServidor>, String> {
    let (status, corpo) = post(destino, "/leonida/saldo", &assinado(chave, "saldo", agora_ms(), &[]))?;
    if !status.contains(" 200 ") {
        return Err(format!("{status} {corpo}"));
    }
    if !corpo.contains("\"ok\": true") && !corpo.contains("\"ok\":true") {
        return Ok(None);
    }
    let n = |c: &str| numero(&corpo, c).ok_or_else(|| format!("resposta sem {c}: {corpo}"));
    Ok(Some(SaldoDoServidor {
        personagem: texto(&corpo, "personagem").unwrap_or_default(),
        carteira: n("carteira")?,
        banco: n("banco")?,
        pendentes: n("pendentes")?,
        armas: texto(&corpo, "armas")
            .unwrap_or_default()
            .split(',')
            .filter_map(|h| u32::from_str_radix(h.trim(), 16).ok())
            .take(8)
            .collect(),
    }))
}

/// LEONIDA 20/12 (plano 010): a versão desta DLL num número (0.11.0 = 1100), para o servidor
/// saber quem está com uma velha.
pub fn versao() -> i64 {
    let mut n = 0i64;
    for parte in env!("CARGO_PKG_VERSION").split('.').take(3) {
        n = n * 100 + parte.parse::<i64>().unwrap_or(0);
    }
    n
}

/// LEONIDA 20/12 (plano 010): "estou aqui, nesta versão". O servidor só deixa jogar quem tem
/// a DLL; é por isto que ele sabe.
pub fn mandar_presenca(destino: &str, chave: &Chave) -> Result<(), String> {
    let (status, corpo) = post(destino, "/leonida/presenca", &assinado(chave, "presenca", agora_ms(), &[("versao", versao())]))?;
    if status.contains(" 200 ") { Ok(()) } else { Err(format!("{status} {corpo}")) }
}

/// Avisa o servidor de um gasto numa loja do jogo. `quando` identifica o gasto: mandar de
/// novo o mesmo não cobra duas vezes.
pub fn mandar_gasto(destino: &str, chave: &Chave, valor: i64, quando: u64) -> Result<(), String> {
    let (status, corpo) = post(destino, "/leonida/gasto", &assinado(chave, "gasto", quando, &[("valor", valor)]))?;
    if status.contains(" 200 ") { Ok(()) } else { Err(format!("{status} {corpo}")) }
}
