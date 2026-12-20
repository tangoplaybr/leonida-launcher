// Partes adaptadas do FasterMP (mods/sixm/src/outfit.rs e outfit_variants.rs,
// build 195), GPL-3.0-or-later; que por sua vez traz partes do GotTwoApples
// (TideOPL), GPL-3.0-or-later.
//! Ler as peças desenhadas num personagem (peça, cor e categoria) e vestir uma
//! peça nele, pelas funções do próprio jogo. Só neste build do jogo: os
//! começos de cada função são conferidos antes de qualquer chamada.

use larp_mod_api::Guid;

const LOCK: usize = 0x4B40;
const UNLOCK: usize = 0x4D9_DAB0;
const NATIVE_LOCK: usize = 0xAAD_44E0;
const PED_OBJECT: usize = 0x526_E340;
const DESCRIBE: usize = 0x1A6_7930;
const PUT_ON: usize = 0x279_7AE0;
const APPEARANCE: usize = 0x50A_16E0;
const CONTEXT: usize = 0x279_9490;
const VALID: usize = 0x3E4_7940;
const INVENTORY: usize = 0x4D_D470;
/// `(objeto, guid de saída, 2)`: o guid de script de uma entidade.
const GUID_OF: usize = 0x1FB_BAC0;
/// As tabelas de entidades do jogo; a 3 é a dos bonecos.
const POOLS: usize = 0xABB_E7C0;
/// A cor "normal" de uma peça.
pub const BASE: u32 = 0x44E2_1C90;
/// O máximo de peças que o registro de um personagem desenhado comporta.
const DESENHADAS: usize = (0x2C0 - 0x168) / 8 * 3;

const COMECOS: [(usize, [u8; 8]); 9] = [
    (GUID_OF, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC5]),
    (INVENTORY, [0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00]),
    (PED_OBJECT, [0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8, 0x86, 0x8F]),
    (DESCRIBE, [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28]),
    (PUT_ON, [0x56, 0x57, 0x48, 0x81, 0xEC, 0x98, 0x00, 0x00]),
    (APPEARANCE, [0x89, 0xC8, 0x25, 0, 0, 0x3E, 0, 0x3D]),
    (CONTEXT, [0x56, 0x48, 0x83, 0xEC, 0x20, 0x31, 0xD2, 0x45]),
    (VALID, [0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x44, 0x89]),
    (0x87_46B0, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48]),
];

/// Uma peça desenhada: o item, a cor (se o jogo a reconhece) e a categoria.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Peca {
    pub item: u32,
    pub cor: Option<u32>,
    pub categoria: u32,
}

fn ler<T: Copy>(em: usize) -> Option<T> {
    let mut valor = std::mem::MaybeUninit::<T>::uninit();
    // SAFETY: cópia segura do próprio processo; falha num endereço ruim.
    let ok = unsafe {
        let bytes = std::slice::from_raw_parts_mut(valor.as_mut_ptr().cast::<u8>(), size_of::<T>());
        crate::copiar(em, bytes)
    };
    // SAFETY: preenchido inteiro quando `ok`.
    ok.then(|| unsafe { valor.assume_init() })
}

/// Se as funções deste build estão onde esperamos.
pub fn conferido(base: usize) -> bool {
    COMECOS.iter().all(|(rva, bytes)| ler::<[u8; 8]>(base + rva) == Some(*bytes))
}

struct Trava(usize);
impl Drop for Trava {
    fn drop(&mut self) {
        // SAFETY: solta a trava que `com_ped` pegou.
        unsafe {
            let soltar: extern "system" fn(usize) = std::mem::transmute(self.0 + UNLOCK);
            soltar(self.0 + NATIVE_LOCK);
        }
    }
}

/// Roda `f` com o objeto do personagem e o contexto do corpo dele (0 ou 1),
/// segurando a mesma trava das nativas do jogo durante tudo.
fn com_ped<R>(base: usize, ped: Guid, f: impl FnOnce(usize, u32) -> Option<R>) -> Option<R> {
    if !conferido(base) {
        return None;
    }
    // SAFETY: funções conferidas acima; a trava é solta ao sair (`Trava`).
    unsafe {
        let pegar: extern "system" fn(usize) = std::mem::transmute(base + LOCK);
        let achar: extern "system" fn(*const Guid) -> usize = std::mem::transmute(base + PED_OBJECT);
        let contexto: extern "system" fn(usize) -> u32 = std::mem::transmute(base + CONTEXT);
        pegar(base + NATIVE_LOCK);
        let _trava = Trava(base);
        let objeto = achar(&ped);
        if objeto == 0 {
            return None;
        }
        let modelo = ler::<usize>(objeto.checked_add(0x20)?)?;
        if modelo == 0 {
            return None;
        }
        let dados = ler::<usize>(modelo.checked_add(0x60)?)?;
        if dados == 0 {
            return None;
        }
        let ctx = contexto(dados);
        if ctx > 1 {
            return None;
        }
        f(objeto, ctx)
    }
}

fn cor_valida(base: usize, ctx: u32, item: u32, cor: u32) -> bool {
    if item == 0 || cor == 0 {
        return false;
    }
    // SAFETY: função conferida; só consulta.
    unsafe {
        let conferir: extern "system" fn(u32, u32, u32) -> u8 = std::mem::transmute(base + VALID);
        conferir(ctx, item, cor) != 0
    }
}

/// As peças desenhadas no personagem agora, e o contexto do corpo dele.
pub fn desenhado(base: usize, ped: Guid) -> Option<(Vec<Peca>, u32)> {
    com_ped(base, ped, |objeto, ctx| {
        let handle = ler::<u32>(objeto.checked_add(0x9C)?)?;
        // SAFETY: função conferida, pela alça do personagem.
        let aparencia = unsafe {
            let pegar: extern "system" fn(u32) -> usize = std::mem::transmute(base + APPEARANCE);
            pegar(handle)
        };
        if aparencia == 0 {
            return None;
        }
        let n = ler::<u32>(aparencia.checked_add(0x160)?)? as usize;
        if n > DESENHADAS {
            return None;
        }
        let mut pecas = Vec::with_capacity(n);
        for i in 0..n {
            let bloco = ler::<usize>(aparencia.checked_add(0x168 + 8 * (i / 3))?)?;
            if bloco == 0 {
                return None;
            }
            let registro = ler::<usize>(bloco.checked_add(40 * (i % 3))?)?;
            if registro == 0 {
                continue;
            }
            let item = ler::<u32>(registro.checked_add(0x50)?)?;
            if item == 0 {
                continue;
            }
            let categoria = ler::<u32>(registro.checked_add(0x54)?)?;
            let cor = ler::<u32>(registro.checked_add(0x3C)?)?;
            let cor = if cor_valida(base, ctx, item, cor) {
                Some(cor)
            } else if cor_valida(base, ctx, item, BASE) {
                Some(BASE)
            } else {
                None
            };
            pecas.push(Peca { item, cor, categoria });
        }
        pecas.sort_unstable_by_key(|p| p.item);
        pecas.dedup_by_key(|p| p.item);
        Some((pecas, ctx))
    })
}

/// Pede ao jogo para vestir `item` na cor `cor` no personagem. A peça entra
/// na fila do jogo: só uma leitura depois prova que entrou.
pub fn vestir(base: usize, ped: Guid, ctx: u32, item: u32, cor: Option<u32>) -> bool {
    if !conferido(base) || item == 0 {
        return false;
    }
    // SAFETY: funções conferidas; buffers nossos, como o próprio jogo chama.
    unsafe {
        let pegar: extern "system" fn(usize) = std::mem::transmute(base + LOCK);
        let achar: extern "system" fn(*const Guid) -> usize = std::mem::transmute(base + PED_OBJECT);
        let descrever: extern "system" fn(u64, u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(base + DESCRIBE);
        let por: extern "system" fn(u64, u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(base + PUT_ON);
        pegar(base + NATIVE_LOCK);
        let _trava = Trava(base);
        let objeto = achar(&ped);
        if objeto == 0 || ler::<[u8; 160]>(objeto).is_none() {
            return false;
        }
        let (contexto, variante) = cor.map_or((0, 0), |c| (ctx, c));
        let mut descricao = [0u32; 4];
        descrever(descricao.as_mut_ptr() as u64, u64::from(item), u64::from(contexto), u64::from(variante), 0, 0);
        if descricao[0] != item
            || (cor.is_some() && (descricao[1] != variante || descricao[2] as u8 != ((contexto as u8) << 4 | 1)))
        {
            return false;
        }
        descricao[2] = descricao[2] & 0xFF00_FFFF | 0x000F_0000;
        let (mut saida, lista) = ([0u32; 4], [0u64; 4]);
        por(saida.as_mut_ptr() as u64, objeto as u64, 1, descricao.as_ptr() as u64, 0, lista.as_ptr() as u64);
        true
    }
}

/// A cor normal de uma peça, se o jogo a aceita neste corpo.
pub fn cor_normal(base: usize, ctx: u32, item: u32) -> Option<u32> {
    cor_valida(base, ctx, item, BASE).then_some(BASE)
}

/// Um item no inventário do personagem: o item, o lugar dele e se está vestido.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Guardado {
    pub item: u32,
    pub lugar: u32,
    pub vestido: bool,
}

/// Tudo o que está no inventário do personagem (o mesmo que o jogo lê para
/// saber o que ele veste).
pub fn inventario(base: usize, ped: Guid) -> Option<Vec<Guardado>> {
    com_ped(base, ped, |objeto, _| {
        let alca = ler::<u32>(objeto.checked_add(0x9C)?)?;
        // SAFETY: função conferida; procura o inventário pela alça do personagem.
        let inv = unsafe {
            let achar: extern "system" fn(u64, u64, u64, u64, u64, u64) -> usize = std::mem::transmute(base + INVENTORY);
            achar(u64::from(alca), 0, 0, 0, 0, 0)
        };
        if inv == 0 {
            return None;
        }
        let mut itens = Vec::new();
        for grupo in 0..8 {
            let g = ler::<usize>(inv.checked_add(112 + 8 * grupo)?)?;
            if g == 0 {
                continue;
            }
            let n = usize::from(ler::<u16>(g.checked_add(16)?)?);
            if n == 0 {
                continue;
            }
            if n > 512 {
                return None;
            }
            let lista = ler::<usize>(g.checked_add(8)?)?;
            if lista == 0 {
                return None;
            }
            for i in 0..n {
                let it = ler::<usize>(lista.checked_add(8 * i)?)?;
                if it == 0 {
                    continue;
                }
                let ficha = ler::<usize>(it.checked_add(56)?)?;
                let item = ler::<u32>(ficha.checked_add(8)?)?;
                let lugar = ler::<u32>(it.checked_add(64)?)?;
                let vestido = ler::<u8>(it.checked_add(68)?)? & 1 != 0;
                if item != 0 {
                    itens.push(Guardado { item, lugar, vestido });
                }
            }
        }
        Some(itens)
    })
}

/// Todos os bonecos que o jogo tem agora, lidos da tabela dele (não da nativa
/// de "bonecos perto", que estraga a memória de script do jogo).
pub fn bonecos(base: usize) -> Option<Vec<Guid>> {
    if !conferido(base) {
        return None;
    }
    // SAFETY: funções conferidas; a tabela é lida com a trava das nativas.
    unsafe {
        let pegar: extern "system" fn(usize) = std::mem::transmute(base + LOCK);
        let guid_de: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_OF);
        pegar(base + NATIVE_LOCK);
        let _trava = Trava(base);
        let tabela = ler::<usize>(base + POOLS + 3 * 8)?;
        if tabela == 0 {
            return None;
        }
        let itens = ler::<usize>(tabela)?;
        let tamanho = ler::<u32>(tabela + 8)? as usize;
        let vagas = (ler::<u32>(tabela + 12)? as usize).min(4096);
        let marcas = ler::<usize>(tabela + 40)?;
        let mascara = ler::<u32>(tabela + 48)?;
        if itens == 0 || tamanho == 0 || marcas == 0 || mascara == 0 {
            return None;
        }
        let mut bytes = vec![0u8; vagas * 4];
        if !crate::copiar(marcas, &mut bytes) {
            return None;
        }
        let mut achados = Vec::new();
        for i in 0..vagas {
            let marca = u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().ok()?);
            if marca & mascara != mascara {
                continue;
            }
            let mut g = [0u64; 2];
            guid_de(itens + i * tamanho, g.as_mut_ptr(), 2);
            let g = Guid { low: g[0], high: g[1] };
            if g.is_some() {
                achados.push(g);
            }
        }
        Some(achados)
    }
}
