//! LEONIDA 19/12 (plano 011, fase 2): teste das armas que o jogo tem e a
//! plataforma ainda não entrega (a `sixm.dll` só dá 15, uma lista fixa). Só no
//! personagem do dono, com o sim dele, pedido por arquivo (`pedido.txt`):
//!
//! - `armas_teste`: as armas de `TESTE`, uma a cada poucos segundos: dá, confere
//!   se chegou, põe na mão, lê a munição e enche. Cada passo é anotado ANTES de
//!   chamar o jogo: se ele cair, o log diz em qual arma foi.
//! - `arma <hex>`: só uma.
//! - `armas_tirar`: tira as que este teste deu.
//!
//! Dar e pôr na mão são as mesmas funções que a plataforma usa
//! (`_GIVE_WEAPON_TO_PED_BY_DESCRIPTOR`, `SET_CURRENT_PED_WEAPON`); tirar também
//! (`_REMOVE_WEAPON_FROM_PED_BY_GUID`, pelo lugar onde a arma é carregada).

use larp_mod_api::{Args, Guid, Mod, game, natives as n};

const DESARMADO: u32 = 0x5595_784f;

/// As que a plataforma já conhece pelo nome e deixa desligadas ("Unproven on own
/// character", `servidor/resources/weapons/weapons.txt`).
pub const TESTE: &[(&str, u32)] = &[
    ("assault-rifle", 0xa13b_cf8e),
    ("spare-pistol", 0x7f02_43fe),
    ("w-10", 0x241c_85a2),
    ("hind", 0x01b4_2dd9),
    ("metal-bat", 0xa856_495a),
    ("baton", 0x3043_58ed),
    ("mallet", 0x72e7_b75c),
    ("cue", 0x25dc_bacc),
    ("diving-knife", 0xec26_da4a),
    ("kitchen-knife", 0x98e7_9c22),
    ("cleaver", 0xd5b2_8de0),
];

fn nome(arma: u32) -> &'static str {
    TESTE.iter().find(|(_, h)| *h == arma).map_or("?", |(n, _)| n)
}

fn tem(m: &Mod, ped: Guid, arma: u32) -> bool {
    m.call(n::HAS_PED_GOT_WEAPON, &Args::new().guid(ped).int(arma as i32).int(0).bool(false)).is_some_and(|r| r.bool())
}

fn valida(m: &Mod, arma: u32) -> Option<bool> {
    m.call(n::IS_WEAPON_VALID, &Args::new().int(arma as i32)).map(|r| r.bool())
}

/// Como a plataforma faz (`world::give_weapon`): sem munição.
fn dar(m: &Mod, ped: Guid, arma: u32) {
    let args = Args::new().guid(ped).u64(0).u64(0).u64(arma.into()).u64(0).u64(0).u64(0).u64(0).int(0);
    m.call(n::_GIVE_WEAPON_TO_PED_BY_DESCRIPTOR, &args);
}

fn por_na_mao(m: &Mod, ped: Guid, arma: u32) {
    m.call(n::SET_CURRENT_PED_WEAPON, &Args::new().guid(ped).int(arma as i32).int(1).int(0).int(0).int(0).int(0));
}

/// A arma que está no lugar `onde` (0 = a da mão).
fn no_lugar(m: &Mod, ped: Guid, onde: i32) -> Option<u32> {
    let mut hash = 0u64;
    m.call(n::GET_CURRENT_PED_WEAPON, &Args::new().guid(ped).ptr(&raw mut hash).int(onde).bool(onde == 0))
        .is_some_and(|r| r.bool())
        .then_some((hash & 0xffff_ffff) as u32)
}

/// Tipo de munição, quanto tem e o máximo.
fn municao(m: &Mod, ped: Guid, arma: u32) -> (Option<u32>, Option<i32>, Option<i32>) {
    let tipo = m.call(n::GET_PED_AMMO_TYPE_FROM_WEAPON, &Args::new().guid(ped).uint(arma)).map(|r| r.uint()).filter(|k| *k != 0);
    let tem = tipo.and_then(|k| m.call(n::GET_PED_AMMO_BY_TYPE, &Args::new().guid(ped).uint(k)).map(|r| r.int()));
    let mut maximo = 0i32;
    let leu = tipo.is_some() && m.call(n::GET_MAX_AMMO, &Args::new().guid(ped).ptr(&raw mut maximo).uint(arma)).is_some();
    (tipo, tem, (leu && maximo > 0).then_some(maximo))
}

/// Tira, como a plataforma (`world::remove_weapon`). None: não está com ele.
fn tirar(m: &Mod, ped: Guid, arma: u32) -> Option<bool> {
    let onde = (0..25).find(|&at| no_lugar(m, ped, at) == Some(arma))?;
    let mut guid = [0u64; 8];
    let achou = m
        .call(n::GET_PED_WEAPON_GUID_AT_ATTACH_POINT, &Args::new().guid(ped).ptr(guid.as_mut_ptr()).int(onde).int(0))
        .is_some_and(|r| r.bool());
    Some(achou && m.call(n::_REMOVE_WEAPON_FROM_PED_BY_GUID, &Args::new().guid(ped).ptr(guid.as_mut_ptr()).int(0)).is_some())
}

#[derive(Default)]
pub struct Fila {
    /// As que faltam, na ordem.
    faltam: Vec<u32>,
    /// A da vez: qual, o passo (0 dar, 1 conferir e pôr na mão, 2 ler) e quando.
    agora: Option<(u32, u8, f64)>,
    proxima_em: f64,
    /// As que este teste deu (para tirar depois).
    pub dadas: Vec<u32>,
}

impl Fila {
    pub fn todas(&mut self) {
        self.faltam = TESTE.iter().map(|(_, h)| *h).collect();
    }

    pub fn uma(&mut self, arma: u32) {
        self.faltam.push(arma);
    }

    pub fn tirar_todas(&mut self, m: &Mod) -> Vec<String> {
        let Some(ped) = game::player_ped(m) else { return vec!["armas: sem personagem".to_owned()] };
        self.faltam.clear();
        self.agora = None;
        let mut linhas = Vec::new();
        for arma in std::mem::take(&mut self.dadas) {
            let r = tirar(m, ped, arma);
            linhas.push(format!("armas: tirar {} {arma:08x}: {}", nome(arma), match r {
                None => "não estava com ele",
                Some(true) => "tirada",
                Some(false) => "o jogo não tirou",
            }));
        }
        if linhas.is_empty() {
            linhas.push("armas: nada a tirar".to_owned());
        }
        linhas
    }

    /// Um passo por vez, com tempo para o jogo. Devolve o que anotar; a linha de
    /// antes de cada chamada sai por `antes` na hora, para o log ficar certo se o
    /// jogo cair.
    pub fn passo(&mut self, m: &Mod, agora: f64, antes: &dyn Fn(&str)) -> Vec<String> {
        let mut linhas = Vec::new();
        if self.agora.is_none() {
            if self.faltam.is_empty() || agora < self.proxima_em {
                return linhas;
            }
            let arma = self.faltam.remove(0);
            self.agora = Some((arma, 0, agora));
        }
        let Some((arma, passo, desde)) = self.agora else { return linhas };
        let Some(ped) = game::player_ped(m) else { return linhas };
        if game::in_any_vehicle(m, ped) != Some(false) {
            return linhas; // a pé: espera
        }
        let rotulo = format!("{} {arma:08x}", nome(arma));
        match passo {
            0 => {
                antes(&format!("armas: {rotulo}: vai dar"));
                let ok = valida(m, arma);
                let ja = tem(m, ped, arma);
                if !ja {
                    dar(m, ped, arma);
                }
                linhas.push(format!("armas: {rotulo}: válida={ok:?}, já tinha={ja}, pedida"));
                self.agora = Some((arma, 1, agora));
            }
            1 if agora - desde >= 2.5 => {
                let chegou = tem(m, ped, arma);
                if chegou {
                    antes(&format!("armas: {rotulo}: vai pôr na mão"));
                    por_na_mao(m, ped, arma);
                    if !self.dadas.contains(&arma) {
                        self.dadas.push(arma);
                    }
                }
                linhas.push(format!("armas: {rotulo}: chegou={chegou}"));
                if chegou {
                    self.agora = Some((arma, 2, agora));
                } else {
                    self.agora = None;
                    self.proxima_em = agora + 2.0;
                }
            }
            2 if agora - desde >= 2.0 => {
                let mao = no_lugar(m, ped, 0).unwrap_or(DESARMADO);
                let (tipo, tinha, maximo) = municao(m, ped, arma);
                if let (Some(k), Some(max)) = (tipo, maximo) {
                    antes(&format!("armas: {rotulo}: vai encher a munição"));
                    m.call(n::SET_PED_AMMO_BY_TYPE, &Args::new().guid(ped).uint(k).int(max).int(0));
                }
                let (_, depois, _) = municao(m, ped, arma);
                linhas.push(format!(
                    "armas: {rotulo}: na mão={} ({mao:08x}), munição tipo={} tinha={tinha:?} depois={depois:?} máximo={maximo:?}",
                    mao == arma,
                    tipo.map_or("nenhuma".to_owned(), |k| format!("{k:08x}")),
                ));
                self.agora = None;
                self.proxima_em = agora + 3.0;
                if self.faltam.is_empty() {
                    linhas.push(format!("armas: teste acabou, {} com ele", self.dadas.len()));
                }
            }
            _ => {}
        }
        linhas
    }
}

/// LEONIDA 20/12 (plano 013): o que o jogo diz de cada arma de uma lista, sem a dar a
/// ninguém: se existe e, se sim, o tipo de munição e o máximo. Para montar o catálogo.
pub fn tipos(m: &Mod, lista: &[u32]) -> Vec<String> {
    let Some(ped) = game::player_ped(m) else { return vec!["sem personagem".to_owned()] };
    lista
        .iter()
        .map(|&arma| {
            let existe = valida(m, arma);
            let (tipo, _, maximo) = if existe == Some(true) { municao(m, ped, arma) } else { (None, None, None) };
            format!(
                "{arma:08x} existe={} municao={} max={}",
                match existe {
                    Some(true) => "sim",
                    Some(false) => "nao",
                    None => "?",
                },
                tipo.map_or("-".to_owned(), |t| format!("{t:08x}")),
                maximo.map_or("-".to_owned(), |x| x.to_string())
            )
        })
        .collect()
}
