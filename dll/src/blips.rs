//! Os ícones do mapa do próprio jogo (lojas, postos, caixas, bancos...), com a
//! posição inteira: x, y e z. Só leitura.
//!
//! A tabela de ícones e os campos de cada vaga são os que o `blipstyle list`
//! do FasterMP lê (`mods/sixm/src/race.rs`, GPL-3.0, jogo 1.0.2.1). Aqui a
//! altura vem junto, porque um lugar do RP precisa dela, e os números saem sem
//! arredondar.

use std::fmt::Write as _;

/// Onde o jogo guarda o endereço da tabela de ícones.
const TABELA: usize = 0x7BC_6828;

fn ler<const N: usize>(em: usize) -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    crate::copiar(em, &mut bytes).then_some(bytes)
}

fn u32_em(em: usize) -> Option<u32> {
    ler::<4>(em).map(u32::from_le_bytes)
}

fn endereco_em(em: usize) -> Option<usize> {
    ler::<8>(em).map(|b| u64::from_le_bytes(b) as usize)
}

/// Todos os ícones vivos: o texto (uma linha por ícone) e quantos são.
///
/// Colunas: handle, estilo, sprite, x, y, z e os dois números que vêm depois
/// do z na vaga (crus, para conferir o que são).
pub fn listar(base: usize) -> Result<(String, usize), String> {
    let tabela = endereco_em(base + TABELA).filter(|t| *t != 0).ok_or("sem tabela de ícones")?;
    let itens = endereco_em(tabela).ok_or("tabela de ícones ilegível")?;
    let tamanho = u32_em(tabela + 8).ok_or("tabela de ícones ilegível")? as usize;
    let quantos = u32_em(tabela + 0xC).ok_or("tabela de ícones ilegível")? as usize;
    if itens == 0 || !(0x14C..=0x1000).contains(&tamanho) || quantos == 0 || quantos > 8192 {
        return Err(format!("tabela de ícones estranha: itens {itens:#x}, tamanho {tamanho:#x}, quantos {quantos}"));
    }
    let mut texto = String::from("# handle\testilo\tsprite\tx\ty\tz\tdc\te0\n");
    let mut vivos = 0;
    let mut vaga = vec![0u8; tamanho];
    for i in 0..quantos {
        if !crate::copiar(itens + i * tamanho, &mut vaga) {
            continue;
        }
        let u = |em: usize| u32::from_le_bytes([vaga[em], vaga[em + 1], vaga[em + 2], vaga[em + 3]]);
        let f = |em: usize| f32::from_le_bytes([vaga[em], vaga[em + 1], vaga[em + 2], vaga[em + 3]]);
        let (handle, estilo) = (u(0x140), u(0x88));
        // Uma vaga viva diz quem é: o seu número em +0x144 e no handle.
        if handle == 0 || estilo == 0 || u(0x144) as usize != i || (handle >> 8) as usize != i {
            continue;
        }
        let em_sprite = (u64::from(u(0x12C)) << 32 | u64::from(u(0x128))) as usize;
        let sprite = if em_sprite == 0 { 0 } else { u32_em(em_sprite + 8).unwrap_or(0) };
        let _ = writeln!(
            texto,
            "{handle:x}\t{estilo:08X}\t{sprite:08X}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}",
            f(0xD0),
            f(0xD4),
            f(0xD8),
            f(0xDC),
            f(0xE0)
        );
        vivos += 1;
    }
    Ok((texto, vivos))
}
