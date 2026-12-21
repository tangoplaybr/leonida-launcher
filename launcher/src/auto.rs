//! LEONIDA 20/12/2026 (plano 010, fase 3): o launcher se atualiza sozinho pelo nosso release.
//!
//! No release: `launcher.json` (`{"tipo": "launcher", "versao": "0.2.0", "build": 200,
//! "sha256": "<do exe>"}`), `launcher.json.sig` (Ed25519 da nossa chave, a mesma do
//! `leonida.json`) e `leonida-launcher.exe`. Ao abrir a janela, uma linha de fundo confere;
//! achando versão mais nova, baixa, confere o SHA-256 e deixa o exe novo ao lado
//! (`<exe>.novo`). Com a janela parada, troca: o exe em uso vira `<exe>.old` (o Windows deixa
//! renomear um exe aberto), o novo toma o nome dele e abre no lugar. Qualquer falha só avisa:
//! nunca impede de jogar com o launcher que já está aqui.

use crate::leonida::{CHAVE, baixar};
use larp_net::update::sha256_hex;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

const MAIOR_TEXTO: u64 = 4096;
const MAIOR_EXE: u64 = 96 << 20;
/// Avisa o launcher que acabou de ser trocado (e qual versão era): não confere de novo.
const VEIO_DE: &str = "LEONIDA_LAUNCHER_ATUALIZADO";

/// O exe novo, conferido e esperando a troca.
static PRONTO: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

#[derive(Deserialize)]
struct Ficha {
    tipo: String,
    versao: String,
    build: u32,
    sha256: String,
}

/// A versão deste launcher no formato do release: 0.2.0 = 200.
pub fn build() -> u32 {
    let mut p = env!("CARGO_PKG_VERSION").split('.').map(|x| x.parse::<u32>().unwrap_or(0));
    let (a, b, c) = (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0));
    a * 10000 + b * 100 + c
}

fn com(exe: &Path, fim: &str) -> PathBuf {
    let mut nome = exe.as_os_str().to_owned();
    nome.push(fim);
    PathBuf::from(nome)
}

/// Começo da janela: conta a troca que acabou de acontecer, apaga a sobra dela e, se não
/// acabou de trocar, confere o release em segundo plano.
pub fn comecar() {
    let Ok(exe) = std::env::current_exe() else { return };
    if let Ok(antes) = std::env::var(VEIO_DE) {
        crate::say!("Launcher Leonida RP atualizado (era a {antes}, agora é a {}).", env!("CARGO_PKG_VERSION"));
    }
    let veio = std::env::var_os(VEIO_DE).is_some();
    std::thread::spawn(move || {
        // O launcher antigo pode ainda estar fechando: tenta por uns segundos.
        let velho = com(&exe, ".old");
        for _ in 0..20 {
            if !velho.exists() || std::fs::remove_file(&velho).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = std::fs::remove_file(com(&exe, ".novo"));
        if veio || std::env::var_os("LEONIDA_SEM_AUTO").is_some() {
            return;
        }
        if let Err(e) = procurar(&exe) {
            crate::say!("Não deu para conferir se há launcher novo ({e}). Segue com este.");
        }
    });
}

/// LEONIDA 20/12 (0.2.5): a versão do launcher novo que já está conferida, esperando a troca.
pub fn esperando() -> Option<String> {
    PRONTO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().map(|(_, v)| v.clone())
}

/// A janela fica aberta por horas: confere de novo de tempos em tempos. Sem barulho se não
/// deu (a próxima volta tenta outra vez).
pub fn conferir_de_novo() {
    if esperando().is_some() || std::env::var_os("LEONIDA_SEM_AUTO").is_some() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = procurar(&exe);
    }
}

/// Uma procura por vez: a do começo pode ainda estar baixando quando a janela confere de novo.
static PROCURANDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn procurar(exe: &Path) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    if PROCURANDO.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let r = procurar_uma(exe);
    PROCURANDO.store(false, Ordering::SeqCst);
    r
}

fn procurar_uma(exe: &Path) -> Result<(), String> {
    let agente: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(300))).build().into();
    let json = baixar(&agente, "launcher.json", MAIOR_TEXTO)?;
    let sig = String::from_utf8(baixar(&agente, "launcher.json.sig", MAIOR_TEXTO)?).map_err(|_| "assinatura ilegível".to_owned())?;
    if !larp_net::identity::verify(CHAVE.trim(), &json, sig.trim()) {
        return Err("a assinatura do release não é a do Leonida RP".into());
    }
    let f: Ficha = serde_json::from_slice(&json).map_err(|e| format!("launcher.json: {e}"))?;
    if f.tipo != "launcher" {
        return Err("launcher.json não é do launcher".into());
    }
    if f.build <= build() {
        return Ok(());
    }
    crate::say!("Launcher Leonida RP {} disponível; baixando...", f.versao);
    let novo = baixar(&agente, "leonida-launcher.exe", MAIOR_EXE)?;
    if !novo.starts_with(b"MZ") || sha256_hex(&novo) != f.sha256.to_ascii_lowercase() {
        return Err("o launcher baixado não é o que o release assinado diz".into());
    }
    let espera = com(exe, ".novo");
    crate::atomic(&espera, &novo).map_err(|e| format!("não deu para gravar ao lado do launcher (a pasta deixa escrever?): {e}"))?;
    crate::say!("Launcher {} conferido; ele se troca assim que nada estiver em andamento.", f.versao);
    *PRONTO.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((espera, f.versao));
    Ok(())
}

/// Chamado pela janela quando nada está em andamento. Se há launcher novo esperando, troca os
/// arquivos e, com `reabrir`, abre o novo: true quando a janela deve fechar.
pub fn trocar_se_pronto(reabrir: bool) -> bool {
    let Some((espera, versao)) = PRONTO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() else {
        return false;
    };
    let Ok(exe) = std::env::current_exe() else { return false };
    let velho = com(&exe, ".old");
    let _ = std::fs::remove_file(&velho);
    if let Err(e) = std::fs::rename(&exe, &velho) {
        crate::say!("O launcher {versao} ficou baixado, mas não deu para trocar ({e}). Baixe o novo no site.");
        return false;
    }
    if let Err(e) = std::fs::rename(&espera, &exe) {
        let _ = std::fs::rename(&velho, &exe);
        crate::say!("O launcher {versao} ficou baixado, mas não deu para trocar ({e}). Baixe o novo no site.");
        return false;
    }
    if !reabrir {
        return false;
    }
    // Saídas nulas: com dois cliques o launcher já soltou o console, e herdá-lo faz o
    // Windows recusar o programa novo (ver o Quick Play em main.rs).
    use std::process::Stdio;
    let novo = std::process::Command::new(&exe)
        .env(VEIO_DE, env!("CARGO_PKG_VERSION"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match novo {
        Ok(_) => true,
        Err(e) => {
            crate::say!("Launcher {versao} instalado; abra de novo para usar ({e}).");
            false
        }
    }
}
