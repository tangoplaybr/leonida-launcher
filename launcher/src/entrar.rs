//! LEONIDA 21/12 (plano 030): o JOGAR deixa o jogo pronto para entrar no Leonida RP Brasil.
//!
//! O FasterMP, ao abrir no modo online, entra sozinho no último servidor em que a pessoa jogou:
//! ele o lê de `last-server.txt` (`host:porta impressão-digital`) na pasta de dados dele
//! (`larp/mods-data/sixm`), junto com `last-server-mode.txt` (`free`). Antes de abrir o jogo, o
//! JOGAR grava ali o nosso servidor, e o jogo entra nele quando a cidade carregar.
//!
//! - O endereço e a impressão digital vêm da lista oficial, pela chave do nosso servidor (a mesma
//!   do selo de online): nada de endereço fixo aqui. Sem a lista, nada muda.
//! - Quem desligou a entrada automática nas configurações do FasterMP continua com ela desligada
//!   (o jogo confere o arquivo dele), e quem quiser outro servidor escolhe no F8.
//! - (O arquivo de controle `larp/control.txt` só é lido pela plataforma de testes: no jogo de
//!   verdade a linha de entrar não faz nada. Testado no PC do dono em 21/12.)

use std::path::Path;

const ULTIMO: &str = "last-server.txt";
const MODO: &str = "last-server-mode.txt";

/// O texto de `last-server.txt`: `host:porta impressão-digital`. Recusa o que não for
/// `host:porta` e 64 dígitos hex, para nunca gravar lixo no lugar do último servidor.
pub fn nota(nosso: &str, digital: &str) -> Result<String, String> {
    let digital = digital.trim().to_ascii_lowercase();
    if digital.len() != 64 || !digital.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("impressão digital inválida".into());
    }
    let (host, porta) = nosso.rsplit_once(':').ok_or("endereço sem porta")?;
    if host.is_empty()
        || nosso.len() > 260
        || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'))
        || porta.parse::<u16>().map_or(true, |p| p == 0)
    {
        return Err("endereço inválido".into());
    }
    Ok(format!("{nosso} {digital}"))
}

/// Grava o nosso servidor como o último, na pasta de dados do FasterMP. Devolve se mudou algo.
fn gravar_em(dados: &Path, texto: &str) -> std::io::Result<bool> {
    let ultimo = dados.join(ULTIMO);
    let modo_ok = std::fs::read_to_string(dados.join(MODO)).is_ok_and(|m| m.trim() == "free");
    if std::fs::read_to_string(&ultimo).is_ok_and(|t| t.trim() == texto) && modo_ok {
        return Ok(false);
    }
    std::fs::create_dir_all(dados)?;
    // Primeiro o servidor, depois o modo, como o próprio jogo faz (um modo velho "story" com o
    // nosso servidor só faz o jogo não entrar sozinho, nunca entrar noutro).
    let tmp = dados.join("last-server.leonida.tmp");
    std::fs::write(&tmp, texto)?;
    std::fs::rename(&tmp, &ultimo)?;
    std::fs::write(dados.join(MODO), "free")?;
    Ok(true)
}

/// O nosso servidor na lista oficial: (`host:porta`, impressão digital).
fn nosso_servidor() -> Result<(String, String), String> {
    let lista = larp_net::list::fetch(larp_net::list::DEFAULT_LIST).map_err(|e| e.to_string())?;
    lista
        .iter()
        .find(|s| s.key.eq_ignore_ascii_case(crate::avisos::CHAVE_DO_SERVIDOR))
        .map(|s| (s.join.clone(), s.listing.fingerprint.clone()))
        .ok_or_else(|| "o servidor não está na lista agora".into())
}

/// Chamado no JOGAR, antes de abrir o jogo. `larp`: a pasta `larp` do jogo escolhido.
/// Nunca impede o jogo de abrir: quem chama só registra o erro.
pub fn preparar(larp: &Path) -> Result<bool, String> {
    let (nosso, digital) = nosso_servidor()?;
    let texto = nota(&nosso, &digital)?;
    gravar_em(&larp.join("mods-data").join("sixm"), &texto).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOSSO: &str = "203.0.113.7:7759";
    const FP: &str = "0d66ba80c9f6dd77cfb7fe5e5c384f9ab21bf4fd74a500bffa60a0e0053ec6ae";

    #[test]
    fn a_nota_e_estrita() {
        assert_eq!(nota(NOSSO, FP).unwrap(), format!("{NOSSO} {FP}"));
        assert_eq!(nota(NOSSO, &FP.to_uppercase()).unwrap(), format!("{NOSSO} {FP}"));
        assert!(nota(NOSSO, "abc").is_err());
        assert!(nota("203.0.113.7", FP).is_err(), "sem porta");
        assert!(nota("203.0.113.7:0", FP).is_err());
        assert!(nota("203.0.113.7:7759\nstory", FP).is_err(), "quebra de linha");
        assert!(nota("a b:7759", FP).is_err());
        assert!(nota(&format!("{}:7759", "a".repeat(300)), FP).is_err());
        assert!(nota("[::1]:30120", FP).is_ok());
        assert!(nota("jogo.leonidarp.com.br:7759", FP).is_ok());
    }

    #[test]
    fn grava_o_servidor_e_o_modo_online() {
        let dir = std::env::temp_dir().join(format!("leonida-entrar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dados = dir.join("mods-data").join("sixm");
        let texto = nota(NOSSO, FP).unwrap();
        // Pasta que ainda não existe (quem nunca abriu o FasterMP).
        assert!(gravar_em(&dados, &texto).unwrap());
        assert_eq!(std::fs::read_to_string(dados.join(ULTIMO)).unwrap(), texto);
        assert_eq!(std::fs::read_to_string(dados.join(MODO)).unwrap(), "free");
        // Igual: não regrava.
        assert!(!gravar_em(&dados, &texto).unwrap());
        // Outro servidor e o modo "story": troca os dois.
        std::fs::write(dados.join(ULTIMO), format!("outro.exemplo:14684 {}", "ab".repeat(32))).unwrap();
        std::fs::write(dados.join(MODO), "story").unwrap();
        assert!(gravar_em(&dados, &texto).unwrap());
        assert_eq!(std::fs::read_to_string(dados.join(ULTIMO)).unwrap(), texto);
        assert_eq!(std::fs::read_to_string(dados.join(MODO)).unwrap(), "free");
        assert!(!dados.join("last-server.leonida.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
