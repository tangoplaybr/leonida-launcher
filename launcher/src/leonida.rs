//! LEONIDA 20/12/2026 (plano 010): o programa do Leonida RP (a DLL `leonida_dinheiro.dll`,
//! fonte em `mods/leonida-dinheiro`), instalado e atualizado a partir dos releases do nosso
//! GitHub. Só entra o que a nossa chave de release assinou e que é mais novo que o instalado.
//!
//! No release: `leonida.json` (`{"versao": "0.11.0", "build": 1100, "sha256": "<da DLL>"}`),
//! `leonida.json.sig` (a assinatura Ed25519 daqueles bytes, em hex) e `leonida_dinheiro.dll`.
//! O servidor do Leonida RP só deixa jogar quem está com ela rodando.

use larp_net::update::sha256_hex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// Onde ficam os arquivos do último release.
const DE: &str = "https://github.com/tangoplaybr/leonida-launcher/releases/latest/download";
/// A metade pública da nossa chave de release: o que assina `leonida.json`.
pub const CHAVE: &str = include_str!("../chave-release.txt");
const NOME: &str = "leonida_dinheiro.dll";
const MAIOR_TEXTO: u64 = 4096;
const MAIOR_DLL: u64 = 64 << 20;

#[derive(Serialize, Deserialize)]
struct Versao {
    versao: String,
    build: u32,
    sha256: String,
    /// Só o `launcher.json` tem: um não passa pelo outro.
    #[serde(default, skip_serializing)]
    tipo: Option<String>,
}

pub(crate) fn baixar(agente: &ureq::Agent, nome: &str, maior: u64) -> Result<Vec<u8>, String> {
    let mut r = agente
        // Para testar a troca sem publicar: LEONIDA_RELEASE_DE=http://127.0.0.1:porta
        .get(format!("{}/{nome}", std::env::var("LEONIDA_RELEASE_DE").unwrap_or_else(|_| DE.to_owned())))
        .header("Cache-Control", "no-cache")
        .call()
        .map_err(|e| format!("{nome}: {e}"))?;
    r.body_mut().with_config().limit(maior).read_to_vec().map_err(|e| format!("{nome}: {e}"))
}

/// A versão assinada do último release, conferida.
fn ultima(agente: &ureq::Agent) -> Result<(Versao, Vec<u8>), String> {
    let json = baixar(agente, "leonida.json", MAIOR_TEXTO)?;
    let sig = String::from_utf8(baixar(agente, "leonida.json.sig", MAIOR_TEXTO)?).map_err(|_| "assinatura ilegível".to_owned())?;
    if !larp_net::identity::verify(CHAVE.trim(), &json, sig.trim()) {
        return Err("a assinatura do release não é a do Leonida RP".into());
    }
    let v: Versao = serde_json::from_slice(&json).map_err(|e| format!("leonida.json: {e}"))?;
    if v.tipo.is_some() {
        return Err("leonida.json não é do programa do Leonida RP".into());
    }
    Ok((v, json))
}

/// LEONIDA 20/12 (0.2.5): a versão instalada em `<mods>\sixm-mods` (a do registro, se o arquivo
/// ainda é o que o registro diz).
pub fn instalada(mods: &Path) -> Option<(String, u32)> {
    let pasta = mods.join("sixm-mods");
    let hash = sha256_hex(&std::fs::read(pasta.join(NOME)).ok()?);
    let v: Versao = serde_json::from_slice(&std::fs::read(pasta.join(".leonida-launcher.json")).ok()?).ok()?;
    (v.sha256 == hash).then_some((v.versao, v.build))
}

/// A versão do último release, se é mais nova que a instalada: para a janela avisar. Não baixa
/// nem troca nada.
pub fn mais_nova(mods: &Path) -> Result<Option<String>, String> {
    let agente: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let (v, _) = ultima(&agente)?;
    Ok((v.build > instalada(mods).map_or(0, |(_, b)| b)).then_some(v.versao))
}

/// Instala ou atualiza o programa do Leonida RP em `<mods>\sixm-mods`, onde o FasterMP
/// carrega os mods nativos. Sem internet e já com uma versão conferida, segue com ela.
pub fn instalar(mods: &Path, jogo_aberto: impl Fn() -> Result<bool, String>) -> Result<(), String> {
    let pasta = mods.join("sixm-mods");
    std::fs::create_dir_all(&pasta).map_err(|e| format!("{}: {e}", pasta.display()))?;
    let alvo = pasta.join(NOME);
    let estado = pasta.join(".leonida-launcher.json");
    let atual = std::fs::read(&alvo).ok();
    let atual_hash = atual.as_deref().map(sha256_hex);
    let conhecida = std::fs::read(&estado)
        .ok()
        .and_then(|b| serde_json::from_slice::<Versao>(&b).ok())
        .filter(|v| atual_hash.as_ref() == Some(&v.sha256));
    let tenho = conhecida.as_ref().map_or(0, |v| v.build);
    crate::say!("Conferindo o programa do Leonida RP...");
    let agente: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(180))).build().into();
    let (v, _) = match ultima(&agente) {
        Ok(r) => r,
        Err(e) if tenho > 0 => {
            crate::say!("Não deu para conferir agora ({e}); fica a versão {} já instalada.", conhecida.map_or(String::new(), |v| v.versao));
            return Ok(());
        }
        Err(e) => return Err(format!("Não deu para baixar o programa do Leonida RP: {e}. Sem ele o servidor não deixa jogar; confira a internet e tente de novo.")),
    };
    if v.build <= tenho {
        crate::say!("Programa do Leonida RP {} em dia.", v.versao);
        return Ok(());
    }
    crate::say!("Baixando o programa do Leonida RP {}...", v.versao);
    let dll = baixar(&agente, NOME, MAIOR_DLL)?;
    if !dll.starts_with(b"MZ") || sha256_hex(&dll) != v.sha256.to_ascii_lowercase() {
        return Err("O arquivo baixado não é o que o release assinado diz. Nada foi trocado.".into());
    }
    if atual.is_some() && jogo_aberto()? {
        // LEONIDA 20/12: com o jogo aberto o INSTALAR segue (como o FasterMP), mas a
        // DLL que o jogo carregou só é trocada com ele fechado.
        crate::say!("Programa do Leonida RP {} baixado e conferido; entra quando você apertar JOGAR ou INSTALAR com o jogo fechado.", v.versao);
        return Ok(());
    }
    if let Some(antes) = atual {
        // Fora da lista de DLLs que o FasterMP carrega (só *.dll).
        super::atomic(&pasta.join(format!("{NOME}.antes")), &antes).map_err(|e| format!("Não guardou a versão anterior: {e}"))?;
    }
    super::atomic(&alvo, &dll).map_err(|e| format!("Não instalou o programa do Leonida RP (o jogo está fechado?): {e}"))?;
    let registro = serde_json::to_vec(&Versao { versao: v.versao.clone(), build: v.build, sha256: v.sha256.to_ascii_lowercase(), tipo: None }).map_err(|e| e.to_string())?;
    super::atomic(&estado, &registro).map_err(|e| format!("Instalado, mas o registro da versão não foi gravado: {e}"))?;
    crate::say!("Programa do Leonida RP {} conferido e instalado.", v.versao);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // LEONIDA 20/12 (0.2.5): precisa da internet (o release de verdade); rodar com --ignored.
    #[test]
    #[ignore]
    fn sem_nada_instalado_o_release_e_mais_novo() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(instalada(t.path()), None);
        let nova = mais_nova(t.path()).unwrap();
        assert!(nova.is_some_and(|v| v.split('.').count() == 3));
    }

    #[test]
    fn a_instalada_e_a_do_registro_se_o_arquivo_confere() {
        let t = tempfile::tempdir().unwrap();
        let pasta = t.path().join("sixm-mods");
        std::fs::create_dir_all(&pasta).unwrap();
        std::fs::write(pasta.join(NOME), b"MZ de teste").unwrap();
        let registro = |sha: &str| format!(r#"{{"versao":"0.11.4","build":1104,"sha256":"{sha}"}}"#);
        std::fs::write(pasta.join(".leonida-launcher.json"), registro(&sha256_hex(b"MZ de teste"))).unwrap();
        assert_eq!(instalada(t.path()), Some(("0.11.4".into(), 1104)));
        // Arquivo trocado por fora: o registro não vale mais.
        std::fs::write(pasta.join(NOME), b"MZ outro").unwrap();
        assert_eq!(instalada(t.path()), None);
    }
}
