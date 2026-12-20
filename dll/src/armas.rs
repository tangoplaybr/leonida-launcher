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
//! LEONIDA 20/12 (plano 013): a mesma fila entrega as armas que o servidor pede (item do
//! inventário virtual usado; volta das armas ao entrar). Ver `Fila::passo`.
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

/// O tipo da caixa do resultado que a nativa cria: a última casa da chamada. Com 0, a
/// varredura de memória de script do jogo pode ler o resultado como cabeçalho e cair
/// (visto no outro porte do jogo; a plataforma passou a mandar este valor). O tipo 4,
/// embutido no jogo, é o mesmo que as nativas de criar usam.
const ID_BOX: u64 = 0x8000_0004;

/// Como a plataforma faz (`world::give_weapon`): sem munição. É assíncrono: a arma
/// chega alguns quadros depois (ou não chega).
fn dar(m: &Mod, ped: Guid, arma: u32) {
    let args = Args::new().guid(ped).u64(0).u64(0).u64(arma.into()).u64(0).u64(0).u64(0).u64(0).u64(ID_BOX);
    m.call(n::_GIVE_WEAPON_TO_PED_BY_DESCRIPTOR, &args);
}

/// LEONIDA 20/12: o 2º jeito, só para arma de fogo que não chegou pelo 1º: a mesma
/// chamada com as casas de munição e de motivo preenchidas como o jogo faz na entrega
/// normal (`1 | ~0 << 32` e `0xE4DF46D5 << 32`). Com tudo zero, só 119 das 168 armas da
/// tabela chegam; pedir munição recusa as que não usam bala (por isso só arma de fogo).
fn dar_com_municao(m: &Mod, ped: Guid, arma: u32) {
    let args = Args::new()
        .guid(ped)
        .u64(0)
        .u64(0)
        .u64(arma.into())
        .u64(1 | (0xffff_ffff_u64 << 32))
        .u64(0xe4df_46d5_u64 << 32)
        .u64(0)
        .u64(0)
        .u64(ID_BOX);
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

/// Tudo o que o personagem leva, na mão (lugar 0) e guardado (os outros lugares), sem
/// repetir a mesma arma e sem as mãos vazias.
fn levando(m: &Mod, ped: Guid) -> Vec<(i32, u32)> {
    let mut lista: Vec<(i32, u32)> = Vec::new();
    for onde in 0..25 {
        if let Some(arma) = no_lugar(m, ped, onde)
            && arma != 0
            && arma != DESARMADO
            && !lista.iter().any(|(_, a)| *a == arma)
        {
            lista.push((onde, arma));
        }
    }
    lista
}

/// Os grupos do jogo (`GET_WEAPONTYPE_GROUP`) das armas longas, que vão nas costas.
const GRUPO_SUBMETRALHADORA: u32 = 0xc6e9_a5c5;
const GRUPOS_LONGOS: [u32; 6] = [
    GRUPO_SUBMETRALHADORA,
    0x39d5_c192, // fuzil
    0x451b_04bc, // metralhadora
    0x3343_1399, // escopeta
    0xb7bb_d827, // precisão (o "rifle" da plataforma, 13a8dc79, também é deste)
    0xa27a_4f9f, // pesada
];

/// O grupo da arma pelo jogo; None se o jogo não souber dizer.
fn grupo(m: &Mod, arma: u32) -> Option<u32> {
    if !m.native_exists(n::GET_WEAPONTYPE_GROUP) {
        return None;
    }
    m.call(n::GET_WEAPONTYPE_GROUP, &Args::new().int(arma as i32)).map(|r| r.uint()).filter(|g| *g != 0)
}

fn de_fogo(m: &Mod, arma: u32) -> bool {
    m.native_exists(n::IS_WEAPON_A_GUN) && m.call(n::IS_WEAPON_A_GUN, &Args::new().int(arma as i32)).is_some_and(|r| r.bool())
}

fn hex_grupo(g: Option<u32>) -> String {
    g.map_or("?".to_owned(), |g| format!("{g:08x}"))
}

/// "0:2f824957/b7bbd827 9:73c0e6bd/33431399" (lugar:arma/grupo).
fn descrever(m: &Mod, lista: &[(i32, u32)]) -> String {
    if lista.is_empty() {
        return "nada".to_owned();
    }
    lista.iter().map(|(onde, arma)| format!("{onde}:{arma:08x}/{}", hex_grupo(grupo(m, *arma)))).collect::<Vec<_>>().join(" ")
}

/// Qual arma guardar para a pedida caber. O jogo leva poucas de cada tipo: a pedida não
/// chega (o `_GIVE` falha calado) enquanto o lugar dela está ocupado. Primeiro a do mesmo
/// grupo; sendo a pedida uma arma longa, depois outra longa (a da mão antes). Nunca as
/// que já foram tiradas nesta vez. Só pela função pura, para ter teste.
fn escolher_para_tirar(pedida: Option<u32>, lista: &[(i32, u32, Option<u32>)], ja: &[u32]) -> Option<u32> {
    let g = pedida?;
    let candidatas: Vec<&(i32, u32, Option<u32>)> = lista.iter().filter(|(_, a, _)| !ja.contains(a)).collect();
    if let Some((_, a, _)) = candidatas.iter().find(|(_, _, ga)| *ga == Some(g)) {
        return Some(*a);
    }
    if !GRUPOS_LONGOS.contains(&g) {
        return None;
    }
    let longa = |ga: &Option<u32>| ga.is_some_and(|x| GRUPOS_LONGOS.contains(&x));
    candidatas
        .iter()
        .find(|(onde, _, ga)| *onde == 0 && longa(ga))
        .or_else(|| candidatas.iter().find(|(_, _, ga)| longa(ga)))
        .map(|(_, a, _)| *a)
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

/// Quanto esperar a arma chegar depois de pedir (é assíncrono; a 1ª vez de uma arma no
/// jogo ainda carrega o modelo). Antes eram 2,5 s, uma conferência só.
const ESPERA_CHEGAR: f64 = 6.0;
/// Quanto insistir para a arma ficar na mão.
const ESPERA_MAO: f64 = 3.0;
/// Quanto dar ao jogo para sumir com a arma guardada antes de pedir de novo.
const ESPERA_GUARDAR: f64 = 1.2;
/// Quantas armas, no máximo, guardar para uma caber.
const MAX_TIRADAS: usize = 2;
/// Pedidos que chegam a menos disto um do outro são a volta das armas ao entrar
/// (`Weapons.restore`, uma a cada 3 s): nessa hora não se guarda nada para caber, fica
/// o que couber. Escolher uma arma no inventário chega sozinho.
const JANELA_VOLTA: f64 = 6.0;
/// Guardar uma arma para a escolhida caber (LEONIDA 20/12). `false` volta ao jeito antigo.
const TROCAR_PARA_CABER: bool = true;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fase {
    Dar,
    Esperar,
    Guardar,
    Mao,
}

struct Vez {
    arma: u32,
    ped: Guid,
    fase: Fase,
    desde: f64,
    olhar_em: f64,
    /// Já pediu do 2º jeito.
    segundo_jeito: bool,
    /// Guardadas para esta caber (devolvidas se ela não chegar).
    tiradas: Vec<u32>,
    /// Já escolhidas para guardar (guardadas ou não): não se escolhe a mesma de novo.
    evitar: Vec<u32>,
    /// Pode guardar outras para caber (escolhida no inventário, não a volta ao entrar).
    pode_trocar: bool,
}

#[derive(Default)]
pub struct Fila {
    /// As que faltam, na ordem, e se cada uma pode guardar outra para caber.
    faltam: Vec<(u32, bool)>,
    vez: Option<Vez>,
    proxima_em: f64,
    /// Quando chegou o último pedido do servidor.
    ultimo_pedido: Option<f64>,
    /// As que este teste deu (para tirar depois).
    pub dadas: Vec<u32>,
}

impl Fila {
    pub fn todas(&mut self) {
        self.faltam = TESTE.iter().map(|(_, h)| (*h, false)).collect();
    }

    /// Pedida à mão no teste (`arma <hex>`): pode trocar.
    pub fn uma(&mut self, arma: u32) {
        if !self.faltam.iter().any(|(a, _)| *a == arma) {
            self.faltam.push((arma, true));
        }
    }

    /// Pedida pelo servidor. Devolve false se já estava na fila (não pede duas vezes).
    pub fn pedida(&mut self, arma: u32, agora: f64) -> bool {
        let volta = self.ultimo_pedido.is_some_and(|u| agora - u < JANELA_VOLTA) || !self.faltam.is_empty() || self.vez.is_some();
        self.ultimo_pedido = Some(agora);
        if volta {
            // A anterior também era da volta: nenhuma das que estão na fila troca.
            for f in &mut self.faltam {
                f.1 = false;
            }
            if let Some(v) = &mut self.vez {
                v.pode_trocar = false;
            }
        }
        if self.vez.as_ref().is_some_and(|v| v.arma == arma) || self.faltam.iter().any(|(a, _)| *a == arma) {
            return false;
        }
        self.faltam.push((arma, !volta));
        true
    }

    pub fn tirar_todas(&mut self, m: &Mod) -> Vec<String> {
        let Some(ped) = game::player_ped(m) else { return vec!["armas: sem personagem".to_owned()] };
        self.faltam.clear();
        self.vez = None;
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

    /// Um passo por vez, com tempo para o jogo. Devolve o que anotar; a linha de antes de
    /// cada chamada que mexe no personagem sai por `antes` na hora, para o log ficar certo
    /// se o jogo cair.
    ///
    /// Dar → Esperar (até 6 s, olhando a cada 0,25 s) → pôr na mão (insiste até 3 s) →
    /// munição. Não chegou: arma de fogo é pedida de novo do 2º jeito; ainda não, e sendo
    /// escolhida no inventário, guarda a que ocupa o lugar dela (no máximo 2) e pede de
    /// novo; não chegou mesmo assim, devolve as guardadas.
    pub fn passo(&mut self, m: &Mod, agora: f64, antes: &dyn Fn(&str)) -> Vec<String> {
        let mut linhas = Vec::new();
        let Some(ped) = game::player_ped(m) else { return linhas };
        if self.vez.is_none() {
            if self.faltam.is_empty() || agora < self.proxima_em {
                return linhas;
            }
            let (arma, pode_trocar) = self.faltam.remove(0);
            self.vez = Some(Vez {
                arma,
                ped,
                fase: Fase::Dar,
                desde: agora,
                olhar_em: agora,
                segundo_jeito: false,
                tiradas: Vec::new(),
                evitar: Vec::new(),
                pode_trocar: pode_trocar && TROCAR_PARA_CABER,
            });
        }
        let Some(mut v) = self.vez.take() else { return linhas };
        let rotulo = format!("{} {:08x}", nome(v.arma), v.arma);
        if v.ped != ped {
            // Outro corpo (trocou de personagem ou de roupa): o pedido recomeça nele.
            linhas.push(format!("armas: {rotulo}: o corpo mudou, pedindo de novo"));
            v.ped = ped;
            v.fase = Fase::Dar;
            v.tiradas.clear();
            v.evitar.clear();
        }
        if game::in_any_vehicle(m, ped) != Some(false) {
            // A pé: espera, com o relógio da fase parado.
            v.desde = agora;
            self.vez = Some(v);
            return linhas;
        }
        if agora < v.olhar_em {
            self.vez = Some(v);
            return linhas;
        }
        match v.fase {
            Fase::Dar => {
                antes(&format!("armas: {rotulo}: vai dar"));
                let ok = valida(m, v.arma);
                let ja = tem(m, ped, v.arma);
                let leva = levando(m, ped);
                if !ja {
                    dar(m, ped, v.arma);
                }
                linhas.push(format!(
                    "armas: {rotulo}: válida={ok:?}, já tinha={ja}, grupo={}, leva [{}], {}",
                    hex_grupo(grupo(m, v.arma)),
                    descrever(m, &leva),
                    if v.pode_trocar { "pedida (escolhida)" } else { "pedida (volta)" }
                ));
                v.fase = Fase::Esperar;
                v.desde = agora;
                v.olhar_em = agora + 0.25;
            }
            Fase::Esperar => {
                v.olhar_em = agora + 0.25;
                if tem(m, ped, v.arma) {
                    antes(&format!("armas: {rotulo}: vai pôr na mão"));
                    por_na_mao(m, ped, v.arma);
                    if !self.dadas.contains(&v.arma) {
                        self.dadas.push(v.arma);
                    }
                    linhas.push(format!("armas: {rotulo}: chegou=true em {:.1} s", agora - v.desde));
                    v.fase = Fase::Mao;
                    v.desde = agora;
                    v.olhar_em = agora + 0.5;
                } else if agora - v.desde >= ESPERA_CHEGAR {
                    let leva = levando(m, ped);
                    if !v.segundo_jeito && de_fogo(m, v.arma) {
                        antes(&format!("armas: {rotulo}: vai dar do 2º jeito"));
                        v.segundo_jeito = true;
                        dar_com_municao(m, ped, v.arma);
                        linhas.push(format!("armas: {rotulo}: não chegou em {ESPERA_CHEGAR} s; pedida do 2º jeito; leva [{}]", descrever(m, &leva)));
                        v.desde = agora;
                    } else {
                        let tirar_qual = if v.pode_trocar && v.evitar.len() < MAX_TIRADAS {
                            let com_grupo: Vec<(i32, u32, Option<u32>)> =
                                leva.iter().filter(|(_, a)| *a != v.arma).map(|(o, a)| (*o, *a, grupo(m, *a))).collect();
                            escolher_para_tirar(grupo(m, v.arma), &com_grupo, &v.evitar)
                        } else {
                            None
                        };
                        if let Some(x) = tirar_qual {
                            antes(&format!("armas: {rotulo}: vai guardar {x:08x} para caber"));
                            let r = tirar(m, ped, x);
                            linhas.push(format!(
                                "armas: {rotulo}: não chegou; guardando {x:08x} para caber ({}); leva [{}]",
                                match r {
                                    None => "não estava com ele",
                                    Some(true) => "pedido ao jogo",
                                    Some(false) => "o jogo não achou",
                                },
                                descrever(m, &leva)
                            ));
                            v.evitar.push(x);
                            if r == Some(true) {
                                v.tiradas.push(x);
                                v.fase = Fase::Guardar;
                                v.desde = agora;
                                v.olhar_em = agora + ESPERA_GUARDAR;
                            } else {
                                // Não deu para guardar essa: no próximo passo escolhe outra (ou desiste).
                                v.desde = agora - ESPERA_CHEGAR;
                            }
                        } else {
                            // Desiste: devolve o que guardou para esta caber.
                            let mao = no_lugar(m, ped, 0).unwrap_or(DESARMADO);
                            linhas.push(format!(
                                "armas: {rotulo}: chegou=false (desistiu{}); na mão {mao:08x}; leva [{}]",
                                if v.segundo_jeito { ", 2 jeitos" } else { "" },
                                descrever(m, &leva)
                            ));
                            for x in std::mem::take(&mut v.tiradas) {
                                if !tem(m, ped, x) {
                                    antes(&format!("armas: {rotulo}: vai devolver {x:08x}"));
                                    dar(m, ped, x);
                                    linhas.push(format!("armas: {rotulo}: devolvida {x:08x} (a que foi guardada para caber)"));
                                }
                            }
                            self.proxima_em = agora + 2.0;
                            return linhas;
                        }
                    }
                }
            }
            Fase::Guardar => {
                let x = v.tiradas.last().copied().unwrap_or(0);
                if tem(m, ped, x) {
                    linhas.push(format!("armas: {rotulo}: o jogo não guardou {x:08x}"));
                    // Ainda está com ele: não conta como guardada (nem é devolvida).
                    v.tiradas.pop();
                }
                antes(&format!("armas: {rotulo}: vai dar de novo"));
                if v.segundo_jeito {
                    dar_com_municao(m, ped, v.arma);
                } else {
                    dar(m, ped, v.arma);
                }
                linhas.push(format!("armas: {rotulo}: pedida de novo, leva [{}]", descrever(m, &levando(m, ped))));
                v.fase = Fase::Esperar;
                v.desde = agora;
                v.olhar_em = agora + 0.25;
            }
            Fase::Mao => {
                let mao = no_lugar(m, ped, 0).unwrap_or(DESARMADO);
                if mao != v.arma && agora - v.desde < ESPERA_MAO {
                    por_na_mao(m, ped, v.arma);
                    v.olhar_em = agora + 0.5;
                    self.vez = Some(v);
                    return linhas;
                }
                let (tipo, tinha, maximo) = municao(m, ped, v.arma);
                if let (Some(k), Some(max)) = (tipo, maximo) {
                    antes(&format!("armas: {rotulo}: vai encher a munição"));
                    m.call(n::SET_PED_AMMO_BY_TYPE, &Args::new().guid(ped).uint(k).int(max).int(0));
                }
                let (_, depois, _) = municao(m, ped, v.arma);
                linhas.push(format!(
                    "armas: {rotulo}: na mão={} ({mao:08x}), munição tipo={} tinha={tinha:?} depois={depois:?} máximo={maximo:?}{}",
                    mao == v.arma,
                    tipo.map_or("nenhuma".to_owned(), |k| format!("{k:08x}")),
                    if v.tiradas.is_empty() {
                        String::new()
                    } else {
                        format!("; guardadas para caber: {}", v.tiradas.iter().map(|x| format!("{x:08x}")).collect::<Vec<_>>().join(" "))
                    }
                ));
                self.proxima_em = agora + 1.0;
                if self.faltam.is_empty() && !self.dadas.is_empty() && cfg!(feature = "teste") {
                    linhas.push(format!("armas: fila vazia, {} dada(s) nesta sessão", self.dadas.len()));
                }
                return linhas;
            }
        }
        self.vez = Some(v);
        linhas
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    const SMG: u32 = GRUPO_SUBMETRALHADORA;
    const ESCOPETA: u32 = 0x3343_1399;
    const PRECISAO: u32 = 0xb7bb_d827;
    const PISTOLA: u32 = 0x18d5_fa97;
    const BRANCA: u32 = 0xd493_21d4;

    #[test]
    fn mesmo_grupo_primeiro() {
        let leva = [(0, 0x73c0_e6bd, Some(ESCOPETA)), (9, 0x13a8_dc79, Some(PRECISAO)), (2, 0x362c_337e, Some(PISTOLA))];
        assert_eq!(escolher_para_tirar(Some(PRECISAO), &leva, &[]), Some(0x13a8_dc79));
    }

    #[test]
    fn longa_tira_a_longa_da_mao_antes() {
        let leva = [(9, 0x2f82_4957, Some(PRECISAO)), (0, 0x73c0_e6bd, Some(ESCOPETA)), (3, 0x57df_654f, Some(BRANCA))];
        assert_eq!(escolher_para_tirar(Some(SMG), &leva, &[]), Some(0x73c0_e6bd));
        assert_eq!(escolher_para_tirar(Some(SMG), &leva, &[0x73c0_e6bd]), Some(0x2f82_4957));
        assert_eq!(escolher_para_tirar(Some(SMG), &leva, &[0x73c0_e6bd, 0x2f82_4957]), None);
    }

    #[test]
    fn curta_nao_tira_longa() {
        let leva = [(0, 0x73c0_e6bd, Some(ESCOPETA))];
        assert_eq!(escolher_para_tirar(Some(PISTOLA), &leva, &[]), None);
        assert_eq!(escolher_para_tirar(Some(BRANCA), &leva, &[]), None);
    }

    #[test]
    fn sem_grupo_nao_tira() {
        let leva = [(0, 0x73c0_e6bd, Some(ESCOPETA))];
        assert_eq!(escolher_para_tirar(None, &leva, &[]), None);
    }

    #[test]
    fn volta_ao_entrar_nao_troca() {
        let mut f = Fila::default();
        // Escolhida sozinha: troca.
        assert!(f.pedida(0x78f7_8bad, 100.0));
        assert_eq!(f.faltam, vec![(0x78f7_8bad, true)]);
        // Outra logo depois: as duas são da volta.
        assert!(f.pedida(0x2f82_4957, 102.0));
        assert_eq!(f.faltam, vec![(0x78f7_8bad, false), (0x2f82_4957, false)]);
        // A mesma de novo não entra duas vezes.
        assert!(!f.pedida(0x2f82_4957, 110.0));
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
