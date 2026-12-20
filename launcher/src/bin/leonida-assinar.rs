//! LEONIDA 20/12 (plano 010): a chave de release do Leonida RP e a assinatura dos releases.
//!
//!     leonida-assinar chave <arquivo.key>              cria a chave (se não existe) e mostra a pública
//!     leonida-assinar assinar <arquivo.key> <arquivo>  escreve <arquivo>.sig (hex)
//!
//! A chave privada fica FORA do repositório (o .gitignore barra *.key). Perdê-la obriga a
//! lançar um launcher novo com outra pública; vazá-la deixa alguém assinar uma DLL falsa.
use larp_net::identity::Identity;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["chave", arquivo] => Identity::load_or_create(Path::new(arquivo))
            .map(|id| println!("{}", id.public_hex()))
            .map_err(|e| e.to_string()),
        ["assinar", chave, arquivo] => (|| {
            let bytes = std::fs::read(Path::new(chave)).map_err(|e| format!("{chave}: {e}"))?;
            let id = Identity::from_pkcs8(&bytes).map_err(|e| e.to_string())?;
            let dados = std::fs::read(arquivo).map_err(|e| format!("{arquivo}: {e}"))?;
            let sig = id.sign_hex(&dados);
            if !larp_net::identity::verify(&id.public_hex(), &dados, &sig) {
                return Err("a assinatura não confere".to_owned());
            }
            std::fs::write(format!("{arquivo}.sig"), &sig).map_err(|e| e.to_string())?;
            println!("{}.sig por {}", arquivo, id.public_hex());
            Ok(())
        })(),
        _ => Err("uso: leonida-assinar chave <arquivo.key> | assinar <arquivo.key> <arquivo>".to_owned()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
