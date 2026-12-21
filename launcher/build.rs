use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=SIXM_HOST_DLL");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sixm_host.dll");
    let bytes = if let Some(path) = env::var_os("SIXM_HOST_DLL") {
        let path = PathBuf::from(path);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path).expect("read SIXM_HOST_DLL");
        assert!(
            bytes.starts_with(b"MZ") && bytes.len() < 64 * 1024 * 1024,
            "SIXM_HOST_DLL must be a Windows DLL"
        );
        bytes
    } else {
        assert!(
            env::var("PROFILE").unwrap() != "release",
            "Release launchers must embed the host: run tools/build_launcher.ps1, or set SIXM_HOST_DLL to the pinned host DLL"
        );
        // Unit tests and development builds do not require a binary checkout.
        Vec::new()
    };
    fs::write(output, bytes).expect("stage embedded FasterMP host");
    recursos();
}

// LEONIDA 20/12 (launcher 0.2.5): o ícone e os dados do programa (nome, versão) dentro do .exe.
// Sem ferramenta de fora: este build.rs escreve o arquivo de recursos (.res) e o linker da
// Microsoft junta. Só no launcher (o `leonida-assinar` é ferramenta nossa).
fn recursos() {
    println!("cargo:rerun-if-changed=arte/icone.ico");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = fs::read("arte/icone.ico").expect("arte/icone.ico");
    let mut res = Vec::new();
    // Todo .res de 32 bits começa por uma entrada vazia.
    res.extend([0u8, 0, 0, 0, 32, 0, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0]);
    res.extend([0u8; 16]);
    let n = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut grupo = vec![0u8, 0, 1, 0];
    grupo.extend((n as u16).to_le_bytes());
    for i in 0..n {
        let e = &ico[6 + 16 * i..22 + 16 * i];
        let tam = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let pos = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        entrada(&mut res, 3, i as u16 + 1, &ico[pos..pos + tam]); // RT_ICON
        grupo.extend(&e[..12]);
        grupo.extend((i as u16 + 1).to_le_bytes());
    }
    entrada(&mut res, 14, 1, &grupo); // RT_GROUP_ICON
    entrada(&mut res, 16, 1, &dados_do_programa()); // RT_VERSION
    let saida = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("leonida.res");
    fs::write(&saida, res).expect("leonida.res");
    println!("cargo:rustc-link-arg-bin=leonida-launcher={}", saida.display());
}

fn entrada(res: &mut Vec<u8>, tipo: u16, nome: u16, dados: &[u8]) {
    res.extend((dados.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    res.extend([0xff, 0xff]);
    res.extend(tipo.to_le_bytes());
    res.extend([0xff, 0xff]);
    res.extend(nome.to_le_bytes());
    res.extend(0u32.to_le_bytes()); // DataVersion
    res.extend(0x1030u16.to_le_bytes()); // MemoryFlags
    res.extend(0x0409u16.to_le_bytes()); // idioma
    res.extend([0u8; 8]); // Version, Characteristics
    res.extend(dados);
    while res.len() % 4 != 0 {
        res.push(0);
    }
}

/// Um bloco do VS_VERSIONINFO: tamanho, tamanho do valor, tipo, chave, valor e filhos, cada
/// parte alinhada em 4 bytes.
fn bloco(chave: &str, valor: &[u8], n_valor: u16, tipo: u16, filhos: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8, 0];
    b.extend(n_valor.to_le_bytes());
    b.extend(tipo.to_le_bytes());
    for u in chave.encode_utf16().chain([0]) {
        b.extend(u.to_le_bytes());
    }
    while b.len() % 4 != 0 {
        b.push(0);
    }
    b.extend(valor);
    for f in filhos {
        while b.len() % 4 != 0 {
            b.push(0);
        }
        b.extend(f);
    }
    let n = b.len() as u16;
    b[..2].copy_from_slice(&n.to_le_bytes());
    b
}

fn texto(chave: &str, valor: &str) -> Vec<u8> {
    let v: Vec<u16> = valor.encode_utf16().chain([0]).collect();
    let bytes: Vec<u8> = v.iter().flat_map(|u| u.to_le_bytes()).collect();
    bloco(chave, &bytes, v.len() as u16, 1, &[])
}

fn dados_do_programa() -> Vec<u8> {
    let versao = env::var("CARGO_PKG_VERSION").unwrap();
    let mut p = versao.split('.').map(|x| x.parse::<u32>().unwrap_or(0));
    let (a, b, c) = (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0));
    let mut fixo = Vec::new();
    for v in [0xFEEF_04BDu32, 0x0001_0000, a << 16 | b, c << 16, a << 16 | b, c << 16, 0x3f, 0, 0x0004_0004, 1, 0, 0, 0] {
        fixo.extend(v.to_le_bytes());
    }
    let textos = bloco(
        "040904B0",
        &[],
        0,
        1,
        &[
            texto("CompanyName", "Leonida RP Brasil"),
            texto("FileDescription", "Launcher Leonida RP"),
            texto("FileVersion", &versao),
            texto("InternalName", "leonida-launcher"),
            texto("OriginalFilename", "Launcher Leonida RP.exe"),
            texto("ProductName", "Leonida RP Brasil"),
            texto("ProductVersion", &versao),
        ],
    );
    let idioma = bloco("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, 0, &[]);
    bloco(
        "VS_VERSION_INFO",
        &fixo,
        fixo.len() as u16,
        0,
        &[bloco("StringFileInfo", &[], 0, 1, &[textos]), bloco("VarFileInfo", &[], 0, 1, &[idioma])],
    )
}
